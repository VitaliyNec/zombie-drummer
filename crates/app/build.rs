//! Значок, сведения о версии и манифест внутри `.exe`.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::{env, fs};

/// Текст песни, который человек кладёт сюда сам. В git он не попадает.
const WORDS: &str = "../../assets/words.txt";
const ASSETS: &str = "../../assets";
const ICON: &str = "../../assets/icon/icon.ico";

/// Окна сообщений в нынешнем виде Windows и чёткость на любом масштабе.
const MANIFEST: &str = r#"
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

/// Украинский (Украина).
const LANGUAGE: u16 = 0x0422;

fn main() -> io::Result<()> {
    // Вся папка, а не файл: пока его нет, следить было бы не за чем
    println!("cargo::rerun-if-changed={ASSETS}");
    println!("cargo::rerun-if-changed=build.rs");
    embed_words()?;
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }
    winresource::WindowsResource::new()
        .set_icon(ICON)
        .set_manifest(MANIFEST)
        .set_language(LANGUAGE)
        .set("ProductName", "Барабани до Zombie")
        .set("FileDescription", "Барабани до Zombie")
        .set("OriginalFilename", "zombie-drummer.exe")
        .set(
            "LegalCopyright",
            "Звуки: AVL Drumkits, Glen MacArthur, CC BY-SA 3.0",
        )
        .compile()
}

/// Кладёт текст туда, откуда его возьмёт программа. Файла нет: собираем без текста.
fn embed_words() -> io::Result<()> {
    let text = match fs::read_to_string(WORDS) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => {
            let text = format!("assets/words.txt: {e}. Save it as UTF-8");
            return Err(io::Error::other(text));
        }
    };
    let out = env::var_os("OUT_DIR").ok_or(ErrorKind::NotFound)?;
    fs::write(Path::new(&out).join("words.txt"), text)
}
