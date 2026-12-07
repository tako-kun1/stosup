#include "win32_window.h"

#include <dwmapi.h>
#include <flutter_windows.h>

#include <algorithm>
#include <limits>
#include <string>

#include "resource.h"

namespace {

/// Window attribute that enables dark mode window decorations.
///
/// Redefined in case the developer's machine has a Windows SDK older than
/// version 10.0.22000.0.
/// See: https://docs.microsoft.com/windows/win32/api/dwmapi/ne-dwmapi-dwmwindowattribute
#ifndef DWMWA_USE_IMMERSIVE_DARK_MODE
#define DWMWA_USE_IMMERSIVE_DARK_MODE 20
#endif

constexpr const wchar_t kWindowClassName[] = L"FLUTTER_RUNNER_WIN32_WINDOW";

// Minimum logical window dimensions to prevent UI overlap or clipping.
constexpr int kMinWindowWidth = 1120;
constexpr int kMinWindowHeight = 720;

/// Registry key for app theme preference.
///
/// A value of 0 indicates apps should use dark mode. A non-zero or missing
/// value indicates apps should use light mode.
constexpr const wchar_t kGetPreferredBrightnessRegKey[] =
  L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
constexpr const wchar_t kGetPreferredBrightnessRegValue[] = L"AppsUseLightTheme";

// The number of Win32Window objects that currently exist.
static int g_active_window_count = 0;

using EnableNonClientDpiScaling = BOOL __stdcall(HWND hwnd);

// Scale helper to convert logical scaler values to physical using passed in
// scale factor
int Scale(int source, double scale_factor) {
  return static_cast<int>(source * scale_factor);
}

// Dynamically resolves |EnableNonClientDpiScaling| from the already-loaded
// User32 module (avoids unsafe DLL search path lookup via LoadLibraryA).
// This API is only needed for PerMonitor V1 awareness mode.
void EnableFullDpiSupportIfAvailable(HWND hwnd) {
  HMODULE user32_module = GetModuleHandleW(L"User32.dll");
  if (!user32_module) {
    return;
  }
  auto enable_non_client_dpi_scaling =
      reinterpret_cast<EnableNonClientDpiScaling*>(
          GetProcAddress(user32_module, "EnableNonClientDpiScaling"));
  if (enable_non_client_dpi_scaling != nullptr) {
    enable_non_client_dpi_scaling(hwnd);
  }
}

// Returns true when Windows prefers dark mode for apps (defaults to dark to
// match Stosup's default palette if the registry key is unavailable).
bool IsSystemDarkMode() {
  DWORD light_mode = 0;
  DWORD light_mode_size = sizeof(light_mode);
  LSTATUS result = RegGetValue(HKEY_CURRENT_USER, kGetPreferredBrightnessRegKey,
                               kGetPreferredBrightnessRegValue,
                               RRF_RT_REG_DWORD, nullptr, &light_mode,
                               &light_mode_size);
  if (result == ERROR_SUCCESS) {
    return light_mode == 0;
  }
  return true;
}

// Background color matching StosupPalette.dark.windowBg (#18181B) and
// StosupPalette.light.windowBg (#F4F5F7) to prevent white/black startup flash.
COLORREF GetPreferredBackgroundColor() {
  return IsSystemDarkMode() ? RGB(0x18, 0x18, 0x1B) : RGB(0xF4, 0xF5, 0xF7);
}

constexpr const wchar_t kWindowStateSection[] = L"Window";
constexpr int kWindowStateMissing = (std::numeric_limits<int>::min)();

std::wstring GetWindowStateDirPath() {
  wchar_t buf[MAX_PATH] = {};
  DWORD len = GetEnvironmentVariableW(L"APPDATA", buf, MAX_PATH);
  if (len == 0 || len >= MAX_PATH) {
    return L"";
  }
  std::wstring dir(buf, len);
  if (!dir.empty() && dir.back() != L'\\' && dir.back() != L'/') {
    dir.push_back(L'\\');
  }
  dir.append(L"Stosup");
  return dir;
}

std::wstring GetWindowStateIniPath() {
  std::wstring dir = GetWindowStateDirPath();
  if (dir.empty()) {
    return L"";
  }
  return dir + L"\\window_state.ini";
}

struct SavedWindowBounds {
  int x = 0;
  int y = 0;
  int width = 0;
  int height = 0;
  bool maximized = false;
};

bool LoadSavedWindowBounds(SavedWindowBounds* out) {
  if (!out) return false;
  std::wstring ini_path = GetWindowStateIniPath();
  if (ini_path.empty()) return false;

  // enabled が明示的に 0 のときは位置・サイズ復元を無効化する
  int enabled =
      GetPrivateProfileIntW(kWindowStateSection, L"enabled", 1, ini_path.c_str());
  if (enabled == 0) {
    return false;
  }

  int x = GetPrivateProfileIntW(kWindowStateSection, L"x", kWindowStateMissing,
                                ini_path.c_str());
  int y = GetPrivateProfileIntW(kWindowStateSection, L"y", kWindowStateMissing,
                                ini_path.c_str());
  int w = GetPrivateProfileIntW(kWindowStateSection, L"width", 0,
                                ini_path.c_str());
  int h = GetPrivateProfileIntW(kWindowStateSection, L"height", 0,
                                ini_path.c_str());
  int maximized = GetPrivateProfileIntW(kWindowStateSection, L"maximized", 0,
                                        ini_path.c_str());

  if (x == kWindowStateMissing || y == kWindowStateMissing || w <= 0 || h <= 0) {
    return false;
  }

  // INI 改ざん等による極端な値で x + w / y + h が符号付き整数オーバーフロー(UB)するのを防止
  x = std::clamp(x, -32768, 32768);
  y = std::clamp(y, -32768, 32768);
  w = std::clamp(w, 1, 16384);
  h = std::clamp(h, 1, 16384);

  // マルチモニタ構成変更後でも画面外へ飛ばないよう最近傍モニタの作業領域へ安全クランプ
  RECT saved_rc{x, y, x + w, y + h};
  HMONITOR monitor = MonitorFromRect(&saved_rc, MONITOR_DEFAULTTONEAREST);
  MONITORINFO mi{};
  mi.cbSize = sizeof(mi);
  if (GetMonitorInfoW(monitor, &mi)) {
    UINT dpi = FlutterDesktopGetDpiForMonitor(monitor);
    double scale = (dpi > 0 ? dpi : 96) / 96.0;
    int min_w = Scale(kMinWindowWidth, scale);
    int min_h = Scale(kMinWindowHeight, scale);
    int work_w = mi.rcWork.right - mi.rcWork.left;
    int work_h = mi.rcWork.bottom - mi.rcWork.top;

    if (work_w > 0) {
      w = std::clamp(w, (std::min)(min_w, work_w), work_w);
    }
    if (work_h > 0) {
      h = std::clamp(h, (std::min)(min_h, work_h), work_h);
    }
    if (x < mi.rcWork.left) x = mi.rcWork.left;
    if (y < mi.rcWork.top) y = mi.rcWork.top;
    if (x + w > mi.rcWork.right) {
      x = (std::max)(static_cast<int>(mi.rcWork.left),
                     static_cast<int>(mi.rcWork.right) - w);
    }
    if (y + h > mi.rcWork.bottom) {
      y = (std::max)(static_cast<int>(mi.rcWork.top),
                     static_cast<int>(mi.rcWork.bottom) - h);
    }
  }

  out->x = x;
  out->y = y;
  out->width = w;
  out->height = h;
  out->maximized = (maximized != 0);
  return true;
}

}  // namespace

// Manages the Win32Window's window class registration.
class WindowClassRegistrar {
 public:
  ~WindowClassRegistrar() = default;

  // Returns the singleton registrar instance.
  static WindowClassRegistrar* GetInstance() {
    if (!instance_) {
      instance_ = new WindowClassRegistrar();
    }
    return instance_;
  }

  // Returns the name of the window class, registering the class if it hasn't
  // previously been registered.
  const wchar_t* GetWindowClass();

  // Unregisters the window class. Should only be called if there are no
  // instances of the window.
  void UnregisterWindowClass();

 private:
  WindowClassRegistrar() = default;

  static WindowClassRegistrar* instance_;

  bool class_registered_ = false;
  HBRUSH background_brush_ = nullptr;
};

WindowClassRegistrar* WindowClassRegistrar::instance_ = nullptr;

const wchar_t* WindowClassRegistrar::GetWindowClass() {
  if (!class_registered_) {
    background_brush_ = CreateSolidBrush(GetPreferredBackgroundColor());
    WNDCLASS window_class{};
    window_class.hCursor = LoadCursor(nullptr, IDC_ARROW);
    window_class.lpszClassName = kWindowClassName;
    window_class.style = CS_HREDRAW | CS_VREDRAW;
    window_class.cbClsExtra = 0;
    window_class.cbWndExtra = 0;
    window_class.hInstance = GetModuleHandle(nullptr);
    window_class.hIcon =
        LoadIcon(window_class.hInstance, MAKEINTRESOURCE(IDI_APP_ICON));
    window_class.hbrBackground = background_brush_;
    window_class.lpszMenuName = nullptr;
    window_class.lpfnWndProc = Win32Window::WndProc;
    RegisterClass(&window_class);
    class_registered_ = true;
  }
  return kWindowClassName;
}

void WindowClassRegistrar::UnregisterWindowClass() {
  UnregisterClass(kWindowClassName, nullptr);
  if (background_brush_ != nullptr) {
    DeleteObject(background_brush_);
    background_brush_ = nullptr;
  }
  class_registered_ = false;
}

Win32Window::Win32Window() {
  ++g_active_window_count;
}

Win32Window::~Win32Window() {
  --g_active_window_count;
  Destroy();
}

bool Win32Window::Create(const std::wstring& title,
                         const Point& origin,
                         const Size& size) {
  Destroy();

  const wchar_t* window_class =
      WindowClassRegistrar::GetInstance()->GetWindowClass();

  restored_maximized_ = false;
  int create_x = 0;
  int create_y = 0;
  int create_w = 0;
  int create_h = 0;

  SavedWindowBounds saved;
  if (LoadSavedWindowBounds(&saved)) {
    create_x = saved.x;
    create_y = saved.y;
    create_w = saved.width;
    create_h = saved.height;
    restored_maximized_ = saved.maximized;
  } else {
    const POINT target_point = {static_cast<LONG>(origin.x),
                                static_cast<LONG>(origin.y)};
    HMONITOR monitor = MonitorFromPoint(target_point, MONITOR_DEFAULTTONEAREST);
    UINT dpi = FlutterDesktopGetDpiForMonitor(monitor);
    double scale_factor = dpi / 96.0;
    create_x = Scale(origin.x, scale_factor);
    create_y = Scale(origin.y, scale_factor);
    create_w = Scale(size.width, scale_factor);
    create_h = Scale(size.height, scale_factor);
  }

  HWND window = CreateWindow(
      window_class, title.c_str(), WS_OVERLAPPEDWINDOW,
      create_x, create_y, create_w, create_h,
      nullptr, nullptr, GetModuleHandle(nullptr), this);

  if (!window) {
    return false;
  }

  UpdateTheme(window);

  return OnCreate();
}

bool Win32Window::Show() {
  return ShowWindow(window_handle_,
                    restored_maximized_ ? SW_SHOWMAXIMIZED : SW_SHOWNORMAL);
}

// static
LRESULT CALLBACK Win32Window::WndProc(HWND const window,
                                      UINT const message,
                                      WPARAM const wparam,
                                      LPARAM const lparam) noexcept {
  if (message == WM_NCCREATE) {
    auto window_struct = reinterpret_cast<CREATESTRUCT*>(lparam);
    SetWindowLongPtr(window, GWLP_USERDATA,
                     reinterpret_cast<LONG_PTR>(window_struct->lpCreateParams));

    auto that = static_cast<Win32Window*>(window_struct->lpCreateParams);
    EnableFullDpiSupportIfAvailable(window);
    that->window_handle_ = window;
  } else if (Win32Window* that = GetThisFromHandle(window)) {
    return that->MessageHandler(window, message, wparam, lparam);
  }

  return DefWindowProc(window, message, wparam, lparam);
}

LRESULT
Win32Window::MessageHandler(HWND hwnd,
                            UINT const message,
                            WPARAM const wparam,
                            LPARAM const lparam) noexcept {
  switch (message) {
    case WM_CLOSE:
      SaveWindowBounds();
      break;

    case WM_DESTROY:
      SaveWindowBounds();
      window_handle_ = nullptr;
      Destroy();
      if (quit_on_close_) {
        PostQuitMessage(0);
      }
      return 0;

    case WM_GETMINMAXINFO: {
      auto* min_max_info = reinterpret_cast<MINMAXINFO*>(lparam);
      HMONITOR monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
      UINT dpi = FlutterDesktopGetDpiForMonitor(monitor);
      double scale_factor = (dpi > 0 ? dpi : 96) / 96.0;
      min_max_info->ptMinTrackSize.x = Scale(kMinWindowWidth, scale_factor);
      min_max_info->ptMinTrackSize.y = Scale(kMinWindowHeight, scale_factor);
      return 0;
    }

    case WM_DPICHANGED: {
      auto newRectSize = reinterpret_cast<RECT*>(lparam);
      LONG newWidth = newRectSize->right - newRectSize->left;
      LONG newHeight = newRectSize->bottom - newRectSize->top;

      SetWindowPos(hwnd, nullptr, newRectSize->left, newRectSize->top, newWidth,
                   newHeight, SWP_NOZORDER | SWP_NOACTIVATE);

      return 0;
    }
    case WM_SIZE: {
      RECT rect = GetClientArea();
      if (child_content_ != nullptr) {
        // Size and position the child window.
        MoveWindow(child_content_, rect.left, rect.top, rect.right - rect.left,
                   rect.bottom - rect.top, TRUE);
      }
      return 0;
    }

    case WM_ACTIVATE:
      if (child_content_ != nullptr) {
        SetFocus(child_content_);
      }
      return 0;

    case WM_ERASEBKGND: {
      HDC hdc = reinterpret_cast<HDC>(wparam);
      RECT rect;
      GetClientRect(hwnd, &rect);
      HBRUSH brush = CreateSolidBrush(GetPreferredBackgroundColor());
      FillRect(hdc, &rect, brush);
      DeleteObject(brush);
      return 1;
    }

    case WM_DWMCOLORIZATIONCOLORCHANGED:
      UpdateTheme(hwnd);
      return 0;
  }

  return DefWindowProc(window_handle_, message, wparam, lparam);
}

void Win32Window::Destroy() {
  OnDestroy();

  if (window_handle_) {
    DestroyWindow(window_handle_);
    window_handle_ = nullptr;
  }
  if (g_active_window_count == 0) {
    WindowClassRegistrar::GetInstance()->UnregisterWindowClass();
  }
}

Win32Window* Win32Window::GetThisFromHandle(HWND const window) noexcept {
  return reinterpret_cast<Win32Window*>(
      GetWindowLongPtr(window, GWLP_USERDATA));
}

void Win32Window::SetChildContent(HWND content) {
  child_content_ = content;
  SetParent(content, window_handle_);
  RECT frame = GetClientArea();

  MoveWindow(content, frame.left, frame.top, frame.right - frame.left,
             frame.bottom - frame.top, true);

  SetFocus(child_content_);
}

RECT Win32Window::GetClientArea() {
  RECT frame;
  GetClientRect(window_handle_, &frame);
  return frame;
}

HWND Win32Window::GetHandle() {
  return window_handle_;
}

void Win32Window::SetQuitOnClose(bool quit_on_close) {
  quit_on_close_ = quit_on_close;
}

bool Win32Window::OnCreate() {
  // No-op; provided for subclasses.
  return true;
}

void Win32Window::OnDestroy() {
  // No-op; provided for subclasses.
}

void Win32Window::UpdateTheme(HWND const window) {
  BOOL enable_dark_mode = IsSystemDarkMode() ? TRUE : FALSE;
  DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE,
                        &enable_dark_mode, sizeof(enable_dark_mode));
}

void Win32Window::SaveWindowBounds() const {
  if (!window_handle_) return;
  std::wstring dir = GetWindowStateDirPath();
  std::wstring ini_path = GetWindowStateIniPath();
  if (dir.empty() || ini_path.empty()) return;

  // enabled=0 の場合はウィンドウ記憶が無効化されているため上書きしない
  int enabled =
      GetPrivateProfileIntW(kWindowStateSection, L"enabled", 1, ini_path.c_str());
  if (enabled == 0) return;

  WINDOWPLACEMENT wp{};
  wp.length = sizeof(wp);
  if (!GetWindowPlacement(window_handle_, &wp)) {
    return;
  }

  const bool is_maximized = (wp.showCmd == SW_SHOWMAXIMIZED) ||
                            (IsZoomed(window_handle_) != FALSE);
  RECT rect{};
  if (!is_maximized && !IsIconic(window_handle_) &&
      GetWindowRect(window_handle_, &rect)) {
    // 通常表示中なら実スクリーン座標をそのまま記録
  } else {
    // 最大化・最小化中はワークスペース座標をスクリーン座標へ補正して記録
    rect = wp.rcNormalPosition;
    HMONITOR monitor = MonitorFromWindow(window_handle_, MONITOR_DEFAULTTONEAREST);
    MONITORINFO mi{};
    mi.cbSize = sizeof(mi);
    if (GetMonitorInfoW(monitor, &mi)) {
      LONG dx = mi.rcWork.left - mi.rcMonitor.left;
      LONG dy = mi.rcWork.top - mi.rcMonitor.top;
      OffsetRect(&rect, dx, dy);
    }
  }

  int w = rect.right - rect.left;
  int h = rect.bottom - rect.top;
  if (w < 400 || h < 300) return;

  CreateDirectoryW(dir.c_str(), nullptr);
  WritePrivateProfileStringW(kWindowStateSection, L"enabled", L"1",
                             ini_path.c_str());
  WritePrivateProfileStringW(kWindowStateSection, L"x",
                             std::to_wstring(rect.left).c_str(),
                             ini_path.c_str());
  WritePrivateProfileStringW(kWindowStateSection, L"y",
                             std::to_wstring(rect.top).c_str(),
                             ini_path.c_str());
  WritePrivateProfileStringW(kWindowStateSection, L"width",
                             std::to_wstring(w).c_str(), ini_path.c_str());
  WritePrivateProfileStringW(kWindowStateSection, L"height",
                             std::to_wstring(h).c_str(), ini_path.c_str());
  WritePrivateProfileStringW(kWindowStateSection, L"maximized",
                             is_maximized ? L"1" : L"0", ini_path.c_str());
}
