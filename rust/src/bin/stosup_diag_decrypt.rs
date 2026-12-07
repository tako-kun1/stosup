use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;

use anyhow::{anyhow, Context, Result};
use stosup_core::diagnostics::{
    decode_key_32, decrypt_diagnostic_report, format_diagnostic_report, generate_keypair_base64,
};

fn print_usage() {
    eprintln!(
        "Stosup 開発者専用 診断レポート復号 / 鍵生成 CLI\n\
         \n\
         使い方:\n\
           1) 鍵ペア生成:\n\
              stosup_diag_decrypt --keygen <秘密鍵の保存先パス> [--force]\n\
           2) 診断レポート復号:\n\
              stosup_diag_decrypt --key <秘密鍵パス> [--input <レポートファイル>]\n\
              (※ --input 省略時は標準入力から診断レポートを読み込みます)\n\
           3) 組み込み公開鍵と秘密鍵の一致セルフ検証:\n\
              stosup_diag_decrypt --key <秘密鍵パス> --verify-embedded\n"
    );
}

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_usage();
        return Ok(());
    }

    if args[0] == "--keygen" {
        let out_path = args
            .get(1)
            .map(PathBuf::from)
            .ok_or_else(|| anyhow!("--keygen の後に秘密鍵の保存先パスを指定してください"))?;
        let force = args.iter().any(|a| a == "--force");
        if out_path.exists() && !force {
            return Err(anyhow!(
                "既にファイルが存在します（既存の秘密鍵を誤って上書きしないよう中断しました。上書きする場合は --force を指定）: {}",
                out_path.display()
            ));
        }
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let (priv_b64, pub_b64) = generate_keypair_base64();
        fs::write(&out_path, format!("{priv_b64}\n"))
            .with_context(|| format!("秘密鍵の保存に失敗しました: {}", out_path.display()))?;
        println!("PRIVATE_KEY_SAVED={}", out_path.display());
        println!("PUBLIC_KEY_B64={pub_b64}");
        return Ok(());
    }

    let mut key_path: Option<PathBuf> = None;
    let mut input_path: Option<PathBuf> = None;
    let mut verify_embedded = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--key" | "-k" => {
                i += 1;
                key_path = args.get(i).map(PathBuf::from);
            }
            "--input" | "-i" => {
                i += 1;
                input_path = args.get(i).map(PathBuf::from);
            }
            "--verify-embedded" => {
                verify_embedded = true;
            }
            other => {
                return Err(anyhow!("不明な引数です: {other}"));
            }
        }
        i += 1;
    }

    let key_path = key_path.ok_or_else(|| anyhow!("--key で秘密鍵ファイルを指定してください"))?;
    let priv_b64 = fs::read_to_string(&key_path)
        .with_context(|| format!("秘密鍵の読み込みに失敗しました: {}", key_path.display()))?;
    let priv_key = decode_key_32(&priv_b64)?;

    if verify_embedded {
        let sample = serde_json::json!({
            "schema_version": 1,
            "verify": "embedded_pubkey_roundtrip_ok",
            "overlay": { "port": 18765, "production_clients": 2, "preview_clients": 1 },
        });
        let report = format_diagnostic_report("0.6.2", "DIAG-VERIFY", &sample)?;
        let decrypted = decrypt_diagnostic_report(&report, priv_key)?;
        let parsed: serde_json::Value = serde_json::from_str(&decrypted)?;
        if parsed != sample {
            return Err(anyhow!("復号結果が元のサンプルと一致しません"));
        }
        println!("VERIFY_OK=true");
        println!("{}", serde_json::to_string_pretty(&parsed)?);
        return Ok(());
    }

    // 異常に巨大な入力によるメモリ枯渇を防ぐため入力上限を 8 MiB に制限
    const MAX_REPORT_BYTES: u64 = 8 * 1024 * 1024;
    let report_text = match input_path {
        Some(p) => {
            let meta = fs::metadata(&p)
                .with_context(|| format!("診断レポートの読み込みに失敗しました: {}", p.display()))?;
            if meta.len() > MAX_REPORT_BYTES {
                return Err(anyhow!("診断レポートが大きすぎます（上限 8 MiB）"));
            }
            fs::read_to_string(&p)
                .with_context(|| format!("診断レポートの読み込みに失敗しました: {}", p.display()))?
        }
        None => {
            let mut buf = String::new();
            io::stdin()
                .take(MAX_REPORT_BYTES + 1)
                .read_to_string(&mut buf)?;
            if buf.len() as u64 > MAX_REPORT_BYTES {
                return Err(anyhow!("診断レポートが大きすぎます（上限 8 MiB）"));
            }
            buf
        }
    };

    let decrypted = decrypt_diagnostic_report(&report_text, priv_key)?;
    match serde_json::from_str::<serde_json::Value>(&decrypted) {
        Ok(val) => println!("{}", serde_json::to_string_pretty(&val)?),
        Err(_) => println!("{decrypted}"),
    }
    Ok(())
}
