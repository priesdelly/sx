//! The token of a plugin at a URL, kept in `config.toml` as text that is not readable at a glance.
//!
//! sx makes a random key once and keeps it in `plugins/secret.key`. The token is sealed with that
//! key (AES-256-GCM), so the config file never holds the token as plain text. The key file sits on
//! the same disk as the config, so this does not stop someone who can read both files.

use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

const PREFIX: &str = "enc1:";
const NONCE: usize = 12;

fn key_path(home: &Path) -> PathBuf {
    home.join("plugins").join("secret.key")
}

/// The key of this sx. It is made on the first use, and only the owner can read the file.
fn key(home: &Path) -> Result<LessSafeKey, String> {
    let path = key_path(home);
    let bytes = match std::fs::read(&path) {
        Ok(b) if b.len() == 32 => b,
        Ok(_) => {
            return Err(format!("{} is not a key: remove it, and add the token again", path.display()));
        }
        Err(_) => {
            let mut fresh = [0u8; 32];
            SystemRandom::new().fill(&mut fresh).map_err(|_| "cannot make a key".to_string())?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            }
            let mut open = std::fs::OpenOptions::new();
            open.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
            match open.open(&path) {
                Ok(mut f) => std::io::Write::write_all(&mut f, &fresh).map_err(|e| format!("cannot write {}: {e}", path.display()))?,
                // Another sx made the key at the same time.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return key(home),
                Err(e) => return Err(format!("cannot write {}: {e}", path.display())),
            }
            fresh.to_vec()
        }
    };
    UnboundKey::new(&AES_256_GCM, &bytes).map(LessSafeKey::new).map_err(|_| "the key is not valid".to_string())
}

/// Seals a token. The result is text for `config.toml`.
pub fn seal(home: &Path, token: &str) -> Result<String, String> {
    let key = key(home)?;
    let mut nonce = [0u8; NONCE];
    SystemRandom::new().fill(&mut nonce).map_err(|_| "cannot make a nonce".to_string())?;
    let mut data = token.as_bytes().to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut data).map_err(|_| "cannot seal the token".to_string())?;
    let mut out = nonce.to_vec();
    out.extend(data);
    Ok(format!("{PREFIX}{}", STANDARD.encode(out)))
}

/// Opens a token that `seal` made.
pub fn open(home: &Path, sealed: &str) -> Result<String, String> {
    let bad = || "the saved token cannot be read: add the plugin again".to_string();
    let raw = STANDARD.decode(sealed.strip_prefix(PREFIX).ok_or_else(bad)?).map_err(|_| bad())?;
    if raw.len() < NONCE {
        return Err(bad());
    }
    let (nonce, rest) = raw.split_at(NONCE);
    let mut data = rest.to_vec();
    let plain = key(home)?.open_in_place(Nonce::try_assume_unique_for_key(nonce).map_err(|_| bad())?, Aad::empty(), &mut data).map_err(|_| bad())?;
    String::from_utf8(plain.to_vec()).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::{open, seal};

    #[test]
    fn a_sealed_token_is_not_plain_and_opens_again() {
        let dir = tempfile::tempdir().unwrap();
        let sealed = seal(dir.path(), "s3cret-token").unwrap();
        assert!(sealed.starts_with("enc1:") && !sealed.contains("s3cret"));
        assert_ne!(sealed, seal(dir.path(), "s3cret-token").unwrap(), "each seal has its own nonce");
        assert_eq!(open(dir.path(), &sealed).unwrap(), "s3cret-token");
        assert_eq!(std::fs::read(dir.path().join("plugins").join("secret.key")).unwrap().len(), 32);
    }

    #[test]
    fn a_foreign_or_damaged_token_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let sealed = seal(dir.path(), "abc").unwrap();
        assert!(open(other.path(), &sealed).is_err(), "another key");
        assert!(open(dir.path(), "plain").is_err());
        assert!(open(dir.path(), &sealed[..sealed.len() - 4]).is_err(), "cut short");
    }
}
