use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ModelId {
  Tiny,
  Base,
  Small,
  Medium,
  Turbo,
  GigaAm,
}

impl ModelId {
  pub const ALL: [Self; 6] = [
    Self::Tiny,
    Self::Base,
    Self::Small,
    Self::Medium,
    Self::Turbo,
    Self::GigaAm,
  ];

  pub fn parse(code: Option<&str>) -> Result<Self, String> {
    match code {
      Some("tiny") => Ok(Self::Tiny),
      None | Some("base") => Ok(Self::Base),
      Some("small") => Ok(Self::Small),
      Some("medium") => Ok(Self::Medium),
      Some("turbo") => Ok(Self::Turbo),
      Some("gigaam") => Ok(Self::GigaAm),
      Some(other) => Err(format!("unknown speech model: {other}")),
    }
  }

  pub fn code(self) -> &'static str {
    match self {
      Self::Tiny => "tiny",
      Self::Base => "base",
      Self::Small => "small",
      Self::Medium => "medium",
      Self::Turbo => "turbo",
      Self::GigaAm => "gigaam",
    }
  }

  pub fn label(self) -> &'static str {
    match self {
      Self::Tiny => "Whisper Tiny (multilingual)",
      Self::Base => "Whisper Base (multilingual)",
      Self::Small => "Whisper Small (multilingual)",
      Self::Medium => "Whisper Medium (multilingual)",
      Self::Turbo => "Whisper large-v3-turbo (multilingual)",
      Self::GigaAm => "GigaAM v4 (Russian + IT, offline)",
    }
  }
}

pub struct PackFile {
  pub name: &'static str,
  pub sha256: &'static str,
  pub size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PackKind {
  Whisper {
    encoder: &'static str,
    decoder: &'static str,
    tokens: &'static str,
  },
  NemoTransducer {
    encoder: &'static str,
    decoder: &'static str,
    joiner: &'static str,
    tokens: &'static str,
  },
}

pub struct PackSpec {
  pub id: &'static str,
  pub base_url: &'static str,
  pub kind: PackKind,
  pub files: &'static [PackFile],
}

pub fn spec(model: ModelId) -> &'static PackSpec {
  match model {
    ModelId::Tiny => &TINY_SPEC,
    ModelId::Base => &BASE_SPEC,
    ModelId::Small => &SMALL_SPEC,
    ModelId::Medium => &MEDIUM_SPEC,
    ModelId::Turbo => &TURBO_SPEC,
    ModelId::GigaAm => &GIGAAM_SPEC,
  }
}

static TINY_SPEC: PackSpec = PackSpec {
  id: "whisper-tiny-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/main",
  kind: PackKind::Whisper {
    encoder: "tiny-encoder.int8.onnx",
    decoder: "tiny-decoder.int8.onnx",
    tokens: "tiny-tokens.txt",
  },
  files: &TINY_FILES,
};

static BASE_SPEC: PackSpec = PackSpec {
  id: "whisper-base-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main",
  kind: PackKind::Whisper {
    encoder: "base-encoder.int8.onnx",
    decoder: "base-decoder.int8.onnx",
    tokens: "base-tokens.txt",
  },
  files: &BASE_FILES,
};

static SMALL_SPEC: PackSpec = PackSpec {
  id: "whisper-small-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main",
  kind: PackKind::Whisper {
    encoder: "small-encoder.int8.onnx",
    decoder: "small-decoder.int8.onnx",
    tokens: "small-tokens.txt",
  },
  files: &SMALL_FILES,
};

static MEDIUM_SPEC: PackSpec = PackSpec {
  id: "whisper-medium-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-medium/resolve/main",
  kind: PackKind::Whisper {
    encoder: "medium-encoder.int8.onnx",
    decoder: "medium-decoder.int8.onnx",
    tokens: "medium-tokens.txt",
  },
  files: &MEDIUM_FILES,
};

static TURBO_SPEC: PackSpec = PackSpec {
  id: "whisper-turbo-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-turbo/resolve/main",
  kind: PackKind::Whisper {
    encoder: "turbo-encoder.int8.onnx",
    decoder: "turbo-decoder.int8.onnx",
    tokens: "turbo-tokens.txt",
  },
  files: &TURBO_FILES,
};

static GIGAAM_SPEC: PackSpec = PackSpec {
  id: "gigaam-v4-ru-en-int8-1",
  base_url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en-2026-11-28/resolve/main",
  kind: PackKind::NemoTransducer {
    encoder: "encoder.int8.onnx",
    decoder: "decoder.onnx",
    joiner: "joiner.onnx",
    tokens: "tokens.txt",
  },
  files: &GIGAAM_FILES,
};

pub const TINY_FILES: [PackFile; 3] = [
  PackFile {
    name: "tiny-encoder.int8.onnx",
    sha256: "d24fb083ae3b1041fc24e97971d60e280c9342201fbb67b0ab428a8b4a51a434",
    size: 12_937_772,
  },
  PackFile {
    name: "tiny-decoder.int8.onnx",
    sha256: "d2fece8dd42771f1df975c6c0445770d0c292bf7547c2cae04a6c0cc57540925",
    size: 89_855_401,
  },
  PackFile {
    name: "tiny-tokens.txt",
    sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    size: 816_730,
  },
];

pub const BASE_FILES: [PackFile; 3] = [
  PackFile {
    name: "base-encoder.int8.onnx",
    sha256: "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11",
    size: 29_120_534,
  },
  PackFile {
    name: "base-decoder.int8.onnx",
    sha256: "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d",
    size: 130_672_026,
  },
  PackFile {
    name: "base-tokens.txt",
    sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    size: 816_730,
  },
];

pub const SMALL_FILES: [PackFile; 3] = [
  PackFile {
    name: "small-encoder.int8.onnx",
    sha256: "4cbe7b22fa9026b843b60a68640c747de05bafb1a11b57edc0e66c232d9f33a9",
    size: 112_442_483,
  },
  PackFile {
    name: "small-decoder.int8.onnx",
    sha256: "acad50b5c782696e91b55914cc5ab4f756f1532f76e22aa6fc615f39fb69a8ee",
    size: 262_226_114,
  },
  PackFile {
    name: "small-tokens.txt",
    sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    size: 816_730,
  },
];

pub const MEDIUM_FILES: [PackFile; 3] = [
  PackFile {
    name: "medium-encoder.int8.onnx",
    sha256: "1c54582b4d829de0089f6cb63bbbdb3bf7555398bacaf855fbecf1a84dfd193e",
    size: 374_196_283,
  },
  PackFile {
    name: "medium-decoder.int8.onnx",
    sha256: "595d00a338a365a7bfa0ca7f296cabc639583bef770ab6130df90f49a6412747",
    size: 571_059_257,
  },
  PackFile {
    name: "medium-tokens.txt",
    sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    size: 816_730,
  },
];

pub const TURBO_FILES: [PackFile; 3] = [
  PackFile {
    name: "turbo-encoder.int8.onnx",
    sha256: "b02dcdf54f348741e93fe732b67d933c8dcb6735655f710640143081db38878b",
    size: 674_716_297,
  },
  PackFile {
    name: "turbo-decoder.int8.onnx",
    sha256: "20accd02388482eb3a46bd615631adfdc85e1eb2c7db9ea3f02a40ffe6b81547",
    size: 361_080_764,
  },
  PackFile {
    name: "turbo-tokens.txt",
    sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    size: 816_730,
  },
];

pub const GIGAAM_FILES: [PackFile; 4] = [
  PackFile {
    name: "encoder.int8.onnx",
    sha256: "fb46dc31e87e4984dae9a2505dceb2cb9bf7b45dc12992dd09425dc0a773ce9d",
    size: 240_077_125,
  },
  PackFile {
    name: "decoder.onnx",
    sha256: "af4b2b18119edd8886f7f1707e425fdf6d33b04fecee10694946c097b75073d2",
    size: 4_600_143,
  },
  PackFile {
    name: "joiner.onnx",
    sha256: "5dd00da87105cefba92ee239a04d6e1fdb8b22c3e8240223aa435da732828aee",
    size: 2_712_927,
  },
  PackFile {
    name: "tokens.txt",
    sha256: "4af4f59269ff664ea6a55838b12fa0cb5e07bd5e019202b4d38b3fbc9275e923",
    size: 9_982,
  },
];

pub fn total_size(files: &[PackFile]) -> u64 {
  files.iter().map(|f| f.size).sum()
}

pub fn pack_dir(app_data: &Path, model: ModelId) -> PathBuf {
  app_data.join("stt").join(spec(model).id)
}

fn part_dir(dir: &Path) -> PathBuf {
  let mut name = dir.file_name().map(|n| n.to_os_string()).unwrap_or_default();
  name.push(".part");
  dir.with_file_name(name)
}

fn backup_dir(dir: &Path) -> PathBuf {
  let mut name = dir.file_name().map(|n| n.to_os_string()).unwrap_or_default();
  name.push(".prev");
  dir.with_file_name(name)
}

pub fn is_installed(dir: &Path, files: &[PackFile]) -> bool {
  files.iter().all(|f| {
    fs::metadata(dir.join(f.name))
      .map(|m| m.is_file() && m.len() == f.size)
      .unwrap_or(false)
  })
}

pub fn clean_leftovers(dir: &Path) {
  let _ = fs::remove_dir_all(part_dir(dir));
  let _ = fs::remove_dir_all(backup_dir(dir));
}

pub fn remove(dir: &Path) -> Result<(), String> {
  clean_leftovers(dir);
  match fs::remove_dir_all(dir) {
    Ok(()) => Ok(()),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(e) => Err(e.to_string()),
  }
}

pub(crate) fn allowed_redirect_url(url: &url::Url, https_only: bool) -> bool {
  if https_only && url.scheme() != "https" {
    return false;
  }
  if !url.username().is_empty() || url.password().is_some() {
    return false;
  }
  url.host_str().is_some_and(|h| {
    let h = h.to_ascii_lowercase();
    h == "huggingface.co"
      || h.ends_with(".huggingface.co")
      || h.ends_with(".hf.co")
      || h == "github.com"
      || h == "objects.githubusercontent.com"
      || h == "release-assets.githubusercontent.com"
  })
}

fn client(https_only: bool) -> Result<reqwest::Client, String> {
  if rustls::crypto::CryptoProvider::get_default().is_none() {
    let _ = rustls::crypto::ring::default_provider().install_default();
  }
  reqwest::Client::builder()
    .https_only(https_only)
    .connect_timeout(Duration::from_secs(15))
    .read_timeout(Duration::from_secs(45))
    .user_agent("TMGR-desktop-stt-pack")
    .redirect(reqwest::redirect::Policy::custom(move |attempt| {
      if attempt.previous().len() < 5 && allowed_redirect_url(attempt.url(), https_only) {
        attempt.follow()
      } else {
        attempt.stop()
      }
    }))
    .build()
    .map_err(|e| e.to_string())
}

fn hex(digest: &[u8]) -> String {
  digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub async fn install(
  dir: &Path,
  base_url: &str,
  files: &[PackFile],
  cancel: &AtomicBool,
  progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(), String> {
  let client = client(base_url.starts_with("https://"))?;
  let part = part_dir(dir);
  let _ = fs::remove_dir_all(&part);
  fs::create_dir_all(&part).map_err(|e| e.to_string())?;
  let result = download_all(&client, &part, base_url, files, cancel, progress).await;
  if let Err(e) = result {
    let _ = fs::remove_dir_all(&part);
    return Err(e);
  }
  let backup = backup_dir(dir);
  let _ = fs::remove_dir_all(&backup);
  let had_existing = dir.exists();
  if had_existing {
    fs::rename(dir, &backup).map_err(|e| {
      let _ = fs::remove_dir_all(&part);
      e.to_string()
    })?;
  }
  if let Err(e) = fs::rename(&part, dir) {
    let _ = fs::remove_dir_all(&part);
    if had_existing {
      let _ = fs::rename(&backup, dir);
    }
    return Err(e.to_string());
  }
  if had_existing {
    let _ = fs::remove_dir_all(&backup);
  }
  Ok(())
}

async fn download_all(
  client: &reqwest::Client,
  part: &Path,
  base_url: &str,
  files: &[PackFile],
  cancel: &AtomicBool,
  progress: &(dyn Fn(u64, u64) + Sync),
) -> Result<(), String> {
  let total = total_size(files);
  let mut done = 0u64;
  progress(0, total);
  for file in files {
    if cancel.load(Ordering::SeqCst) {
      return Err("cancelled".to_owned());
    }
    let url = format!("{}/{}", base_url.trim_end_matches('/'), file.name);
    let mut response = client
      .get(&url)
      .send()
      .await
      .map_err(|e| e.to_string())?
      .error_for_status()
      .map_err(|e| e.to_string())?;
    let mut out = fs::File::create(part.join(file.name)).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut written = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
      if cancel.load(Ordering::SeqCst) {
        return Err("cancelled".to_owned());
      }
      written += chunk.len() as u64;
      if written > file.size {
        return Err(format!("{} is larger than expected", file.name));
      }
      hasher.update(&chunk);
      out.write_all(&chunk).map_err(|e| e.to_string())?;
      progress(done + written, total);
    }
    out.flush().map_err(|e| e.to_string())?;
    out.sync_all().map_err(|e| e.to_string())?;
    if written != file.size || hex(&hasher.finalize()) != file.sha256 {
      return Err(format!("{} failed the integrity check", file.name));
    }
    done += written;
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::io::{Read, Write};
  use std::net::TcpListener;
  use std::sync::atomic::AtomicU64;
  use std::sync::Arc;

  fn sha(bytes: &[u8]) -> &'static str {
    Box::leak(hex(&Sha256::digest(bytes)).into_boxed_str())
  }

  fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
      for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut buf = [0u8; 2048];
        let n = stream.read(&mut buf).unwrap_or(0);
        let head = String::from_utf8_lossy(&buf[..n]).to_string();
        let path = head.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_owned();
        match files.iter().find(|(name, _)| *name == path) {
          Some((_, body)) => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(body);
          }
          None => {
            let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
          }
        }
      }
    });
    format!("http://127.0.0.1:{port}")
  }

  fn tmp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tmgr-stt-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
  }

  #[tokio::test]
  async fn installs_verified_files_atomically_and_reports_progress() {
    let (a, b) = (vec![1u8; 4096], vec![2u8; 2048]);
    let base = serve(vec![("a.onnx", a.clone()), ("b.txt", b.clone())]);
    let files = vec![
      PackFile { name: "a.onnx", sha256: sha(&a), size: a.len() as u64 },
      PackFile { name: "b.txt", sha256: sha(&b), size: b.len() as u64 },
    ];
    let root = tmp("ok");
    let dir = root.join("pack");
    let last = AtomicU64::new(0);
    install(&dir, &base, &files, &AtomicBool::new(false), &|got, total| {
      assert_eq!(total, 6144);
      last.store(got, Ordering::SeqCst);
    })
    .await
    .unwrap();
    assert_eq!(last.load(Ordering::SeqCst), 6144);
    assert!(is_installed(&dir, &files));
    assert!(!part_dir(&dir).exists());
  }

  #[tokio::test]
  async fn rejects_wrong_hash_and_leaves_no_partial_pack() {
    let (a, b) = (vec![1u8; 100], vec![2u8; 100]);
    let base = serve(vec![("a.onnx", a.clone()), ("b.txt", vec![9u8; 100])]);
    let files = vec![
      PackFile { name: "a.onnx", sha256: sha(&a), size: 100 },
      PackFile { name: "b.txt", sha256: sha(&b), size: 100 },
    ];
    let root = tmp("hash");
    let dir = root.join("pack");
    let err = install(&dir, &base, &files, &AtomicBool::new(false), &|_, _| {}).await.unwrap_err();
    assert!(err.contains("b.txt"), "{err}");
    assert!(!dir.exists() && !part_dir(&dir).exists());
  }

  #[tokio::test]
  async fn cancel_stops_download_and_cleans_up() {
    let a = vec![1u8; 4000];
    let base = serve(vec![("a.onnx", a.clone())]);
    let files = vec![PackFile { name: "a.onnx", sha256: sha(&a), size: 4000 }];
    let root = tmp("cancel");
    let dir = root.join("pack");
    let cancel = Arc::new(AtomicBool::new(true));
    let err = install(&dir, &base, &files, &cancel, &|_, _| {}).await.unwrap_err();
    assert_eq!(err, "cancelled");
    assert!(!dir.exists() && !part_dir(&dir).exists());
  }

  #[test]
  fn redirect_allowlist_permits_only_hf_and_github_https_without_credentials() {
    assert!(allowed_redirect_url(&url::Url::parse("https://huggingface.co/x").unwrap(), true));
    assert!(allowed_redirect_url(&url::Url::parse("https://us.aws.cdn.hf.co/xet/file").unwrap(), true));
    assert!(allowed_redirect_url(&url::Url::parse("https://cdn-lfs.huggingface.co/x").unwrap(), true));
    assert!(allowed_redirect_url(&url::Url::parse("https://github.com/k2-fsa/sherpa-onnx/releases/download/x/y.onnx").unwrap(), true));
    assert!(allowed_redirect_url(&url::Url::parse("https://objects.githubusercontent.com/x").unwrap(), true));
    assert!(allowed_redirect_url(&url::Url::parse("https://release-assets.githubusercontent.com/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("http://huggingface.co/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("http://github.com/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("https://evil.com/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("https://hf.co.evil.com/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("https://github.com.evil.com/x").unwrap(), true));
    assert!(!allowed_redirect_url(&url::Url::parse("https://u:p@huggingface.co/x").unwrap(), true));
  }

  #[test]
  fn pinned_manifests_are_valid_multilingual_packs() {
    assert_eq!(
      ModelId::ALL,
      [
        ModelId::Tiny,
        ModelId::Base,
        ModelId::Small,
        ModelId::Medium,
        ModelId::Turbo,
        ModelId::GigaAm,
      ]
    );
    for model in ModelId::ALL {
      let s = spec(model);
      assert!(s.files.iter().all(|f| f.sha256.len() == 64 && f.sha256.bytes().all(|b| b.is_ascii_hexdigit()) && f.size > 0));
      match s.kind {
        PackKind::Whisper { encoder, decoder, tokens } => {
          assert_eq!(s.files.len(), 3);
          assert!(s.files.iter().any(|f| f.name == encoder));
          assert!(s.files.iter().any(|f| f.name == decoder));
          assert!(s.files.iter().any(|f| f.name == tokens));
          assert!(s.base_url.starts_with("https://huggingface.co/csukuangfj/sherpa-onnx-whisper-"));
        }
        PackKind::NemoTransducer { encoder, decoder, joiner, tokens } => {
          assert_eq!(s.files.len(), 4);
          assert!(s.files.iter().any(|f| f.name == encoder));
          assert!(s.files.iter().any(|f| f.name == decoder));
          assert!(s.files.iter().any(|f| f.name == joiner));
          assert!(s.files.iter().any(|f| f.name == tokens));
          assert!(s.base_url.starts_with("https://huggingface.co/csukuangfj/sherpa-onnx-nemo-transducer-"));
        }
      }
      assert!(!s.id.contains(".en"));
      assert!(total_size(s.files) > 0);
    }
  }

  #[test]
  fn model_id_round_trips_and_rejects_unknown() {
    assert_eq!(ModelId::parse(None).unwrap(), ModelId::Base);
    for (code, expected, id, prefix) in [
      ("tiny", ModelId::Tiny, "whisper-tiny-int8-1", "tiny"),
      ("base", ModelId::Base, "whisper-base-int8-1", "base"),
      ("small", ModelId::Small, "whisper-small-int8-1", "small"),
      ("medium", ModelId::Medium, "whisper-medium-int8-1", "medium"),
      ("turbo", ModelId::Turbo, "whisper-turbo-int8-1", "turbo"),
    ] {
      let parsed = ModelId::parse(Some(code)).unwrap();
      assert_eq!(parsed, expected);
      assert_eq!(parsed.code(), code);
      let s = spec(parsed);
      assert_eq!(s.id, id);
      assert_eq!(
        s.kind,
        PackKind::Whisper {
          encoder: s.files[0].name,
          decoder: s.files[1].name,
          tokens: s.files[2].name,
        }
      );
      assert_eq!(s.files[0].name, format!("{prefix}-encoder.int8.onnx"));
      assert_eq!(s.files[1].name, format!("{prefix}-decoder.int8.onnx"));
      assert_eq!(s.files[2].name, format!("{prefix}-tokens.txt"));
      assert_eq!(s.base_url, format!("https://huggingface.co/csukuangfj/sherpa-onnx-whisper-{prefix}/resolve/main"));
    }
    let gigaam = ModelId::parse(Some("gigaam")).unwrap();
    assert_eq!(gigaam, ModelId::GigaAm);
    assert_eq!(gigaam.code(), "gigaam");
    assert!(gigaam.label().contains("GigaAM"));
    let gs = spec(gigaam);
    assert_eq!(gs.id, "gigaam-v4-ru-en-int8-1");
    assert_eq!(
      gs.kind,
      PackKind::NemoTransducer {
        encoder: "encoder.int8.onnx",
        decoder: "decoder.onnx",
        joiner: "joiner.onnx",
        tokens: "tokens.txt",
      }
    );
    assert_eq!(total_size(gs.files), 247_400_177);
    assert!(ModelId::parse(Some("large-v3")).is_err());
  }
}
