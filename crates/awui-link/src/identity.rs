//! This computer's Ed25519 link identity: one key, created once, never regenerated silently.
//!
//! The key is the computer. A peer pins its SHA-256 fingerprint, so a lost or replaced key is a
//! different computer and the only recovery is a fresh link. That is why `load_or_create` treats an
//! unreadable `identity.json` as a hard error instead of minting a replacement underneath the owner.
//!
//! The fingerprint hashes the public key's `SubjectPublicKeyInfo` DER, the bytes that also appear in
//! the TLS certificate, so a pin and a certificate's key are one value (B3, F2).
//!
//! Four BIP-39 words name the key in the UI so two people can compare them by voice. They are
//! derived, not chosen: the same fingerprint always gives the same words.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use sha2::{Digest, Sha256};

/// The identity file's name inside the caller's state folder.
pub const IDENTITY_FILE: &str = "identity.json";

/// The SAS domain, so these words never collide with another scheme's.
const SAS_DOMAIN: &[u8] = b"awui-link sas";

/// Shown in the Advanced fold and the CLI: twelve lowercase hex characters, four groups of three.
const SHORT_FINGERPRINT_LEN: usize = 12;

/// Four BIP-39 words, the 4 × 11 bits of a 44-bit cut of the domain-separated digest.
const WORD_COUNT: usize = 4;

const WORDS_TEXT: &str = include_str!("words.txt");

/// The fixed DER header every Ed25519 `SubjectPublicKeyInfo` shares: SEQUENCE, `AlgorithmIdentifier`
/// 1.3.101.112, BIT STRING with 32 bytes. Only the trailing key bytes differ.
const ED25519_SPKI_PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];

/// Why an identity could not be created or read. A bad file stays a hard error, so a caller knows
/// whether it may fall back to making a new key or must ask the owner to fix the file.
#[derive(Debug)]
pub enum IdentityError {
    /// The file exists but is not the shape this module writes.
    Malformed { path: PathBuf, reason: String },
    /// Reading or writing the file failed for an OS reason.
    Io(io::Error),
}

impl std::fmt::Display for IdentityError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed { path, reason } => write!(out, "malformed identity file {}: {reason}", path.display()),
            Self::Io(error) => write!(out, "identity file: {error}"),
        }
    }
}

impl std::error::Error for IdentityError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Malformed { .. } => None,
        }
    }
}

impl From<io::Error> for IdentityError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The on-disk shape. `v` leaves room for a wider key without breaking old files.
#[derive(serde::Serialize, serde::Deserialize)]
struct IdentityFile {
    v: u8,
    /// Raw 32-byte public key, base64url without padding.
    public_key: String,
    /// PKCS#8 v2 DER, base64url without padding.
    private_key: String,
}

/// This computer's link identity.
#[derive(Clone)]
pub struct Identity {
    public_key: [u8; 32],
    /// The exact `SubjectPublicKeyInfo` DER the certificate carries and the fingerprint hashes.
    spki: [u8; 44],
    pkcs8: Vec<u8>,
    fingerprint: String,
}

// The private key would bury a log line, so show the public fingerprint and nothing secret.
impl std::fmt::Debug for Identity {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Identity").field("fingerprint", &self.fingerprint).finish_non_exhaustive()
    }
}

impl Identity {
    /// Reads `dir/identity.json`, or creates it when missing.
    ///
    /// Creates `dir` at mode 0700. A missing file is made atomically at mode 0600; an existing file
    /// that does not parse is an [`IdentityError::Malformed`] and is left exactly as found.
    ///
    /// # Errors
    /// [`IdentityError::Malformed`] when the file is not this module's shape (never regenerated), and
    /// [`IdentityError::Io`] when the folder cannot be made, read, or written.
    pub fn load_or_create(dir: &Path) -> Result<Self, IdentityError> {
        fs::create_dir_all(dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        let path = dir.join(IDENTITY_FILE);
        let bytes = match fs::read(&path) {
            Ok(bytes) => {
                // An identity copied in with looser bits must not stay readable by another account.
                set_file_private(&path);
                bytes
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::generate().persist(dir),
            Err(error) => return Err(error.into()),
        };
        Self::from_file_bytes(&path, &bytes)
    }

    /// Makes a fresh identity in memory without touching the disk.
    ///
    /// # Panics
    /// Panics when the OS entropy source fails: a link identity without a key is useless, and there
    /// is no caller-side recovery.
    #[must_use]
    pub fn generate() -> Self {
        // `SystemRandom` only fails when the OS entropy source is broken; that is not recoverable
        // here, and a link feature without a key is useless, so it panics with the reason.
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("the OS entropy source");
        // Generated documents are PKCS#8 v2 with the public key, so this parse cannot fail. Panic
        // rather than hand out an identity without its fingerprint if ring ever tightens it.
        let keypair = Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("a just-generated key");
        Self::from_keypair(&keypair, document.as_ref().to_vec())
    }

    fn from_keypair(keypair: &Ed25519KeyPair, pkcs8: Vec<u8>) -> Self {
        let mut public_key = [0_u8; 32];
        public_key.copy_from_slice(keypair.public_key().as_ref());
        let spki = spki_of(&public_key);
        let fingerprint = fingerprint_for_public_key_spki(&spki);
        Self { public_key, spki, pkcs8, fingerprint }
    }

    /// Writes this identity into `dir/identity.json` at mode 0600: temp file, flush, hard link into
    /// place, so two start-ups racing each other keep whichever file landed first rather than a
    /// half copy. Filesystems without hard links fall back to a rename.
    fn persist(self, dir: &Path) -> Result<Self, IdentityError> {
        let file = IdentityFile {
            v: 1,
            public_key: base64url(&self.public_key),
            private_key: base64url(&self.pkcs8),
        };
        let tmp = dir.join(format!(".identity.{}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut created = options.open(&tmp)?;
        created.write_all(&serde_json::to_vec_pretty(&file).map_err(io::Error::other)?)?;
        created.write_all(b"\n")?;
        created.sync_all()?;
        drop(created);
        let target = dir.join(IDENTITY_FILE);
        match fs::hard_link(&tmp, &target) {
            Ok(()) => {
                let _ = fs::remove_file(&tmp);
            }
            // A concurrent creator won: drop this identity and use the file that landed.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let _ = fs::remove_file(&tmp);
                return Self::load_existing(dir);
            }
            // No hard links here (FAT, some network mounts): the target is still missing, so a
            // rename gives the same "one file wins" result.
            Err(_) => fs::rename(&tmp, &target)?,
        }
        // Best effort: the entry's durability is the folder's, and a lost identity only costs a
        // re-link, not a wrong one.
        if let Ok(folder) = File::open(dir) {
            let _ = folder.sync_all();
        }
        Ok(self)
    }

    /// Recovers the file when this process lost a creation race; the identity it made is dropped.
    fn load_existing(dir: &Path) -> Result<Self, IdentityError> {
        let path = dir.join(IDENTITY_FILE);
        let bytes = fs::read(&path)?;
        Self::from_file_bytes(&path, &bytes)
    }

    fn from_file_bytes(path: &Path, bytes: &[u8]) -> Result<Self, IdentityError> {
        let file: IdentityFile = serde_json::from_slice(bytes).map_err(|error| IdentityError::Malformed { path: path.into(), reason: error.to_string() })?;
        if file.v != 1 {
            return Err(IdentityError::Malformed { path: path.into(), reason: format!("unsupported version {}: this awui is too old for this file", file.v) });
        }
        let public_key = base64url_decode(&file.public_key).map_err(|reason| IdentityError::Malformed { path: path.into(), reason: format!("public_key: {reason}") })?;
        if public_key.len() != 32 {
            return Err(IdentityError::Malformed { path: path.into(), reason: format!("public_key is {} bytes, not 32", public_key.len()) });
        }
        let pkcs8 = base64url_decode(&file.private_key).map_err(|reason| IdentityError::Malformed { path: path.into(), reason: format!("private_key: {reason}") })?;
        // `from_pkcs8` verifies that the public half belongs to the private half, so a spliced file
        // cannot pass with a mismatched fingerprint.
        let keypair = Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|error| IdentityError::Malformed { path: path.into(), reason: format!("private_key: {error}") })?;
        if keypair.public_key().as_ref() != public_key {
            return Err(IdentityError::Malformed { path: path.into(), reason: "private_key and public_key disagree".into() });
        }
        Ok(Self::from_keypair(&keypair, pkcs8))
    }

    /// The raw 32-byte Ed25519 public key.
    #[must_use]
    pub fn public_key_bytes(&self) -> &[u8] {
        &self.public_key
    }

    /// The public key's `SubjectPublicKeyInfo` DER, the bytes a peer hashes for its pin.
    #[must_use]
    pub fn public_key_spki(&self) -> &[u8] {
        &self.spki
    }

    /// The private key as PKCS#8 v2 DER: the form `rcgen` signs certificates with and rustls loads.
    #[must_use]
    pub fn pkcs8_der(&self) -> &[u8] {
        &self.pkcs8
    }

    /// Lowercase hex SHA-256 of the SPKI, 64 characters. The whole value is the pin; no name or
    /// address stands in for it.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        self.fingerprint.clone()
    }

    /// The same pin as raw bytes, for pin stores and `tls::Fingerprint`.
    #[must_use]
    pub fn fingerprint_bytes(&self) -> [u8; 32] {
        fingerprint_of_public_key_der(&self.spki)
    }

    /// The same fingerprint as shown to people: twelve characters in groups of three.
    #[must_use]
    pub fn short_fingerprint(&self) -> String {
        group_of_three(&self.fingerprint[..SHORT_FINGERPRINT_LEN])
    }

    /// Four BIP-39 words derived from this fingerprint alone, for comparing a key on one screen.
    #[must_use]
    pub fn sas_words(&self) -> [String; WORD_COUNT] {
        sas_words(&self.fingerprint)
    }

    /// Four BIP-39 words both sides compute from their own pair. The two fingerprints are sorted
    /// first (as lowercase hex strings), so A→B and B→A agree whatever order the caller holds.
    #[must_use]
    pub fn sas_pair(&self, other_fingerprint: &str) -> [String; WORD_COUNT] {
        sas_pair(&self.fingerprint, other_fingerprint)
    }
}

/// Four BIP-39 words from two fingerprints, ordered by the hex text so both ends match.
#[must_use]
pub fn sas_pair(one: &str, other: &str) -> [String; WORD_COUNT] {
    let (low, high) = if one <= other { (one, other) } else { (other, one) };
    sas_from_parts(&[low.as_bytes(), high.as_bytes()])
}

/// Four BIP-39 words from one fingerprint, for comparing a single computer's key.
#[must_use]
pub fn sas_words(fingerprint: &str) -> [String; WORD_COUNT] {
    sas_from_parts(&[fingerprint.as_bytes()])
}

/// The pin value for a certificate's `SubjectPublicKeyInfo` DER.
#[must_use]
pub fn fingerprint_for_public_key_spki(spki: &[u8]) -> String {
    hex(&Sha256::digest(spki))
}

/// The same pin as raw bytes, for `tls::Fingerprint` and pin stores that compare 32 bytes.
#[must_use]
pub fn fingerprint_of_public_key_der(spki: &[u8]) -> [u8; 32] {
    Sha256::digest(spki).into()
}

/// The 2048 BIP-39 English words, in their canonical index order.
///
/// # Panics
/// Panics when `words.txt` does not hold exactly 2048 lines: every word's index would be wrong.
#[must_use]
pub fn bip39_words() -> &'static [&'static str] {
    // A corrupted list moves every word's index, which is worse than a test failure: check it once.
    static WORDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        let words: Vec<&'static str> = WORDS_TEXT.lines().map(str::trim).filter(|word| !word.is_empty()).collect();
        assert_eq!(words.len(), 2048, "words.txt must hold the 2048 BIP-39 English words");
        words
    })
}

/// `SHA-256("awui-link sas" ‖ parts)` read as 4 × 11 bits, each addressing one word.
///
/// The digest's first 44 bits are read big-endian, so every one of the four words carries real
/// entropy; a narrower cut would leave the last word nearly constant.
fn sas_from_parts(parts: &[&[u8]]) -> [String; WORD_COUNT] {
    let mut hasher = Sha256::new();
    hasher.update(SAS_DOMAIN);
    for part in parts {
        hasher.update(part);
    }
    let digest = hasher.finalize();
    let bits = u64::from_be_bytes([digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]]) >> 20;
    let words = bip39_words();
    std::array::from_fn(|index| {
        // Word `index` is bits 44-11·(index+1) .. +11 of the 44 bits held; 0..2047 indexes the list.
        words[((bits >> (33 - 11 * index)) & 0x7ff) as usize].to_owned()
    })
}

fn set_file_private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn spki_of(public_key: &[u8; 32]) -> [u8; 44] {
    let mut spki = [0_u8; 44];
    spki[..ED25519_SPKI_PREFIX.len()].copy_from_slice(&ED25519_SPKI_PREFIX);
    spki[ED25519_SPKI_PREFIX.len()..].copy_from_slice(public_key);
    spki
}

fn group_of_three(text: &str) -> String {
    text.as_bytes().chunks(3).map(|chunk| std::str::from_utf8(chunk).expect("hex is ASCII")).collect::<Vec<_>>().join(" ")
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0xf)] as char);
    }
    out
}

// No base64 crate: unpadded URL-safe is two lines of arithmetic each way, and the crate would be
// one more runtime dependency for a file only this module reads.

fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let packed = (u32::from(chunk[0]) << 16) | (chunk.get(1).copied().map_or(0, u32::from) << 8) | chunk.get(2).copied().map_or(0, u32::from);
        for shift in [18, 12, 6, 0] {
            out.push(ALPHABET[((packed >> shift) & 0x3f) as usize] as char);
        }
    }
    // Drop the padding characters the final partial group does not use.
    let used = bytes.len() % 3;
    out.truncate(out.len() - if used == 0 { 0 } else { 3 - used });
    out
}

fn base64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut packed = 0_u32;
    let mut bits = 0_u32;
    for (index, character) in text.bytes().enumerate() {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return Err(format!("unexpected character {character:?} at {index}")),
        };
        packed = (packed << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((packed >> bits) & 0xff).expect("masked to a byte"));
        }
    }
    // The leftover bits are padding zeros; any true bit there means the text was cut short.
    if bits > 0 && packed & ((1 << bits) - 1) != 0 {
        return Err("leftover bits are not zero".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-link-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn word_list_is_the_canonical_ordered_list() {
        let words = bip39_words();
        assert_eq!(words.len(), 2048);
        assert_eq!(words.first(), Some(&"abandon"));
        assert_eq!(words.last(), Some(&"zoo"));
        assert_eq!(words.iter().filter(|word| **word == "zoo").count(), 1);
    }

    #[test]
    fn generated_identity_round_trips_through_the_file() {
        let dir = temp_dir("identity-round-trip");
        let made = Identity::load_or_create(&dir).expect("create");
        let path = dir.join(IDENTITY_FILE);
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let fingerprint = made.fingerprint();
        assert_eq!(fingerprint, hex(&Sha256::digest(made.public_key_spki())));
        assert_eq!(fingerprint.len(), 64);
        assert_eq!(made.short_fingerprint().len(), 15);
        assert_eq!(made.short_fingerprint().replace(' ', ""), fingerprint[..12]);
        assert_eq!(made.public_key_spki().len(), 44);
        assert_eq!(&made.public_key_spki()[12..], made.public_key_bytes());

        let again = Identity::load_or_create(&dir).expect("load");
        assert_eq!(again.fingerprint(), fingerprint);
        assert_eq!(again.public_key_bytes(), made.public_key_bytes());
        assert_eq!(again.public_key_spki(), made.public_key_spki());
        assert_eq!(again.pkcs8_der(), made.pkcs8_der());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn generated_documents_are_stable_and_self_consistent() {
        let made = Identity::generate();
        let pkcs8 = made.pkcs8_der();
        let parsed = Ed25519KeyPair::from_pkcs8(pkcs8).expect("parse");
        assert_eq!(parsed.public_key().as_ref(), made.public_key_bytes());
    }

    #[test]
    fn a_malformed_file_is_a_hard_error_and_is_not_replaced() {
        for (name, body) in [("garbage", "not json".as_bytes()), ("version", br#"{"v":2,"public_key":"","private_key":""}"#), ("short-key", br#"{"v":1,"public_key":"AAAA","private_key":"AAAA"}"#)] {
            let dir = temp_dir(&format!("identity-bad-{name}"));
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join(IDENTITY_FILE);
            fs::write(&path, body).unwrap();
            let error = Identity::load_or_create(&dir).expect_err(name);
            assert!(matches!(error, IdentityError::Malformed { .. }), "{name}: {error}");
            assert_eq!(fs::read(&path).unwrap(), body, "{name}: file was rewritten");
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn a_spliced_file_is_rejected() {
        let one = Identity::generate();
        let two = Identity::generate();
        let dir = temp_dir("identity-spliced");
        fs::create_dir_all(&dir).unwrap();
        let file = IdentityFile { v: 1, public_key: base64url(one.public_key_bytes()), private_key: base64url(two.pkcs8_der()) };
        let path = dir.join(IDENTITY_FILE);
        fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
        let error = Identity::load_or_create(&dir).expect_err("spliced");
        assert!(error.to_string().contains("disagree"), "{error}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_loose_file_is_tightened_on_load() {
        let dir = temp_dir("identity-loose");
        let made = Identity::load_or_create(&dir).expect("create");
        let path = dir.join(IDENTITY_FILE);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let again = Identity::load_or_create(&dir).expect("load");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(again.fingerprint(), made.fingerprint());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_keys_are_bare_and_consistent() {
        assert_eq!(base64url(&[0xfb, 0xef, 0xbe]), "----");
        assert_eq!(base64url(&[0xfb, 0xef]), "--8");
        assert_eq!(base64url_decode("--8").unwrap(), vec![0xfb, 0xef]);
        for length in 0..40_usize {
            let bytes: Vec<u8> = (0..length).map(|index| (index * 37 + 3) as u8).collect();
            assert_eq!(base64url_decode(&base64url(&bytes)).unwrap(), bytes);
            assert!(!base64url(&bytes).contains('='));
        }
        assert!(base64url_decode("a b").is_err());
    }

    #[test]
    fn words_are_four_list_members_and_agree_both_ways() {
        let a = Identity::generate();
        let b = Identity::generate();
        let words = a.sas_pair(&b.fingerprint());
        assert_eq!(words, b.sas_pair(&a.fingerprint()));
        assert_eq!(words, sas_pair(&a.fingerprint(), &b.fingerprint()));
        for word in &words {
            assert!(bip39_words().contains(&word.as_str()), "{word}");
        }
        assert_eq!(a.sas_words(), a.sas_words());
        assert_ne!(a.sas_words(), words);
        // Four independent 11-bit cuts: a pair word list is not dominated by one repeated word.
        assert!(words.iter().collect::<std::collections::HashSet<_>>().len() >= 2);
    }

    #[test]
    fn a_pair_word_set_changes_when_a_key_changes() {
        let a = Identity::generate();
        let b = Identity::generate();
        let c = Identity::generate();
        assert_ne!(a.sas_pair(&b.fingerprint()), a.sas_pair(&c.fingerprint()));
    }

    #[test]
    fn same_fingerprint_gives_the_same_words() {
        let one = Identity::generate();
        assert_eq!(sas_words(&one.fingerprint()), sas_from_parts(&[hex(&Sha256::digest(one.public_key_spki())).as_bytes()]));
    }
}
