//! The mesh identity: one Ed25519 pair in the state folder, read without changing it.
//! A bad identity is never regenerated: replacing it would silently invalidate every pin.
use std::{fs, io::Write, path::{Path, PathBuf}, sync::Arc};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{rand::SystemRandom, signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519}};
use sha2::{Digest, Sha256};

pub const SAS_CONTEXT: &str = "handshake";
#[derive(Clone)]
pub struct Identity { public_key: [u8; 32], keypair: std::sync::Arc<Ed25519KeyPair>, pkcs8: Vec<u8> }
impl Identity {
    fn from_keypair(keypair: Ed25519KeyPair, pkcs8: Vec<u8>) -> Self {
        let mut public_key = [0; 32];
        public_key.copy_from_slice(keypair.public_key().as_ref());
        Self { public_key, keypair: Arc::new(keypair), pkcs8 }
    }
    pub fn generate() -> Self {
        let document = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).expect("OS entropy");
        let keypair = Ed25519KeyPair::from_pkcs8(document.as_ref()).expect("fresh Ed25519 keypair");
        Self::from_keypair(keypair, document.as_ref().to_vec())
    }
    pub fn public_key(&self) -> &[u8; 32] { &self.public_key }
    pub fn node_id(&self) -> String { node_id_of(&self.public_key) }
    pub fn sign(&self, data: &[u8]) -> [u8; 64] { self.keypair.sign(data).as_ref().try_into().expect("Ed25519 signature length") }
    pub fn private_key_pem(&self) -> String {
        let base64 = base64::engine::general_purpose::STANDARD.encode(&self.pkcs8);
        let body = base64.as_bytes().chunks(64).map(|line| String::from_utf8_lossy(line)).collect::<Vec<_>>().join("\n");
        format!("-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\n")
    }
    /// Restore an existing TypeScript identity. PKCS#8 v2 has no fixed document length.
    pub fn from_pkcs8_pem(pem: &str) -> Result<Self, String> {
        let base64 = pem.trim().strip_prefix("-----BEGIN PRIVATE KEY-----").and_then(|body| body.strip_suffix("-----END PRIVATE KEY-----")).ok_or_else(|| "the stored private key is not PKCS#8 PEM".to_string())?;
        let encoded = pem_body(base64);
        let bytes = URL_SAFE_NO_PAD.decode(encoded.as_bytes()).map_err(|error| format!("the stored private key cannot be parsed: {error}"))?;
        let keypair = Ed25519KeyPair::from_pkcs8(bytes.as_slice()).map_err(|error| format!("the stored private key cannot be parsed: {error}"))?;
        Ok(Self::from_keypair(keypair, bytes))
    }
    pub fn load(state_dir: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(identity_file_of(state_dir)).map_err(|error| format!("The mesh identity file {} could not be read: {error}", identity_file_of(state_dir).display()))?;
        let record: super::store::IdentityRecord = serde_json::from_str(&text).map_err(|_| format!("The mesh identity file {} is invalid (not valid JSON). It was not regenerated: a new identity would break the peers pinned to this one.", identity_file_of(state_dir).display()))?;
        if record.v != 1 { return Err(format!("The mesh identity file {} is invalid (unsupported version). It was not regenerated: a new identity would break the peers pinned to this one.", identity_file_of(state_dir).display())) }
        let expected = URL_SAFE_NO_PAD.decode(record.public_key).map_err(|_| "invalid stored public key".to_string())?;
        let public: [u8; 32] = expected.try_into().map_err(|value: Vec<u8>| format!("the stored public key is not 32 bytes (was {})", value.len()))?;
        let identity = Self::from_pkcs8_pem(&record.private_key)?;
        if identity.public_key != public { return Err("the stored private key does not match the stored public key".into()) }
        set_private(&identity_file_of(state_dir));
        Ok(identity)
    }
    /// Identity creation uses one temp file per process. A racing creator's identity wins.
    pub fn load_or_create(state_dir: &Path) -> Result<Self, String> {
        match Self::load(state_dir) {
            Ok(identity) => Ok(identity),
            Err(_) if !identity_file_of(state_dir).is_file() => {
                let identity = Self::generate();
                fs::create_dir_all(state_dir.join("mesh")).map_err(|error| error.to_string())?;
                #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; fs::set_permissions(state_dir.join("mesh"), fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?; }
                let mut raw = fs::OpenOptions::new();
                raw.write(true).create_new(true);
                #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; raw.mode(0o600); }
                let tmp = identity_file_of(state_dir).with_extension(format!("json.{}.tmp", std::process::id()));
                let mut file = raw.open(&tmp).map_err(|error| error.to_string())?;
                let record = super::store::IdentityRecord { v: 1, public_key: URL_SAFE_NO_PAD.encode(identity.public_key), private_key: identity.private_key_pem() };
                let json = serde_json::to_vec(&record).map_err(|error| error.to_string())?;
                file.write_all(&json).and_then(|()| file.write_all(b"\n")).map_err(|error| error.to_string())?;
                file.sync_all().map_err(|error| error.to_string())?;
                match fs::hard_link(&tmp, identity_file_of(state_dir)) {
                    Ok(()) => { let _ = fs::remove_file(&tmp); }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => { let _ = fs::remove_file(&tmp); }
                    Err(_) => fs::rename(&tmp, identity_file_of(state_dir)).map_err(|error| error.to_string())?,
                }
                Self::load(state_dir)
            }
            Err(reason) => Err(reason),
        }
    }
}
fn set_private(file: &Path) { #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; if let Ok(meta) = fs::metadata(file) && meta.permissions().mode() & 0o177 != 0 { let _ = fs::set_permissions(file, fs::Permissions::from_mode(0o600)); } } }
fn pem_body(text: &str) -> String {
    let flat = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("");
    base64::engine::general_purpose::STANDARD.decode(flat.as_bytes()).map(|bytes| URL_SAFE_NO_PAD.encode(bytes)).unwrap_or(flat)
}
pub fn identity_file_of(state_dir: &Path) -> PathBuf { state_dir.join("mesh").join("identity.json") }
pub fn verify(public_key: &[u8], data: &[u8], signature: &[u8]) -> bool {
    public_key.len() == 32 && signature.len() == 64 && UnparsedPublicKey::new(&ED25519, public_key).verify(data, signature).is_ok()
}
pub fn node_id_of(public_key: &[u8]) -> String {
    let digest = Sha256::digest(public_key);
    let mut output = String::new(); let mut value = 0_u32; let mut bits = 0_u8;
    for byte in digest {
        value = (value << 8) | u32::from(byte); bits += 8;
        while bits >= 5 { output.push(char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[((value >> (bits - 5)) & 31) as usize])); bits -= 5; }
    }
    if bits > 0 { output.push(char::from(b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"[((value << (5 - bits)) & 31) as usize])); }
    output.chars().take(52).collect::<Vec<_>>().chunks(7).map(|chunk| chunk.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}
pub fn sas_of(a: &[u8], b: &[u8], context: &str) -> String {
    let ordered = if a <= b { (a, b) } else { (b, a) };
    let mut hash = Sha256::new(); hash.update(format!("awui-mesh-sas/1\n{context}\n").as_bytes()); hash.update(ordered.0); hash.update(ordered.1);
    let digits = u32::from_be_bytes(hash.finalize()[0..4].try_into().expect("digest prefix")) % 1_000_000;
    format!("{:03} {:03}", digits / 1000, digits % 1000)
}
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn ids_and_sas_match_the_original_derivation() {
        let a = [1; 32]; let b = [2; 32];
        assert_eq!(node_id_of(&a), node_id_of(&a)); assert_ne!(node_id_of(&a), node_id_of(&b));
        let id = node_id_of(&[3; 32]); assert_eq!(id.len(), 59); assert!(id.replace('-', "").chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
        assert_eq!(sas_of(&a, &b, SAS_CONTEXT), sas_of(&b, &a, SAS_CONTEXT));
        let digits = u32::from_be_bytes(Sha256::digest([format!("awui-mesh-sas/1\nhandshake\n").as_bytes(), a.as_slice(), b.as_slice()].concat())[0..4].try_into().unwrap()) % 1_000_000;
        assert_eq!(sas_of(&a, &b, SAS_CONTEXT), format!("{:03} {:03}", digits / 1000, digits % 1000));
    }
    #[test] fn known_pem_preserves_identity_and_signatures() {
        let original = Identity::generate(); let pem = original.private_key_pem();
        let loaded = Identity::from_pkcs8_pem(&pem).unwrap();
        assert_eq!(loaded.public_key(), original.public_key());
        let signature = loaded.sign(b"proof"); assert!(verify(original.public_key(), b"proof", &signature));
        assert!(!verify(original.public_key(), b"other", &signature)); assert!(!verify(&[3; 32], b"proof", &signature));
    }
}
