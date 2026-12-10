//! One self-signed TLS 1.3 certificate whose key *is* the identity key (B3, F2).
//!
//! A terminating relay can only pass the pin check by presenting this key, so TLS itself fails on a
//! swapped link. The certificate is generated from scratch at each start rather than cached: it is
//! cheap, and a fresh one-year validity is never stale.
//!
//! The certificate is deliberately not an authority and has no name a verifier trusts: the pin (the
//! SPKI fingerprint) is the trust, which is why both callers install a pinned verifier.

use std::time::{SystemTime, UNIX_EPOCH};

use rcgen::{CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, KeyPair, KeyUsagePurpose, SerialNumber, date_time_ymd, PublicKeyData};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

use crate::identity::Identity;

/// Why a certificate could not be made; only a key or DER disagreement gets here in practice.
#[derive(Debug)]
pub enum CertError {
    /// `rcgen` rejected the identity key or the parameters.
    Rcgen(rcgen::Error),
    /// The signing key rcgen parsed is not the identity key, so its SPKI would not match the pin.
    KeyMismatch,
}

impl std::fmt::Display for CertError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rcgen(error) => write!(out, "certificate: {error}"),
            Self::KeyMismatch => write!(out, "certificate key is not the identity key"),
        }
    }
}

impl std::error::Error for CertError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Rcgen(error) => Some(error),
            Self::KeyMismatch => None,
        }
    }
}

impl From<rcgen::Error> for CertError {
    fn from(error: rcgen::Error) -> Self {
        Self::Rcgen(error)
    }
}

/// A certificate for one identity, in the shapes rustls takes.
pub struct IdentityCertificate {
    der: CertificateDer<'static>,
    private_key: PrivateKeyDer<'static>,
    certificate_pem: String,
    private_pem: String,
    /// The SPKI fingerprint; equal to the identity's own, asserted when the certificate is made.
    fingerprint: String,
}

impl IdentityCertificate {
    /// Signs a fresh certificate with the identity key and proves the certificate's key hashes to
    /// the identity's fingerprint before handing it out.
    ///
    /// # Errors
    /// [`CertError::Rcgen`] when rcgen rejects the key or parameters, and [`CertError::KeyMismatch`]
    /// when the parsed key is not the identity's (so the pin could not hold).
    pub fn for_identity(identity: &Identity) -> Result<Self, CertError> {
        let signing_key = KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(identity.pkcs8_der()), &rcgen::PKCS_ED25519)?;
        // `pkcs8_der` carries the same key, but pin the fact: a converter change that lost the key
        // would otherwise publish a certificate whose fingerprint nobody pinned.
        if signing_key.subject_public_key_info() != identity.public_key_spki() {
            return Err(CertError::KeyMismatch);
        }

        let days = days_since_epoch()?;
        let (year, month, day) = civil_from_days(days - 1);
        let (end_year, end_month, end_day) = civil_from_days(days + 365);

        let mut name = DistinguishedName::new();
        name.push(DnType::CommonName, format!("awui-link {}", identity.short_fingerprint()));
        let mut params = CertificateParams::new(vec![format!("{}.awui-link", &identity.fingerprint()[..16])])?;
        params.distinguished_name = name;
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth, ExtendedKeyUsagePurpose::ClientAuth];
        // A serial from the fingerprint's first bytes keeps two reissues of one key distinct enough
        // for logs while needing no clock or randomness.
        params.serial_number = Some(SerialNumber::from_slice(&Sha256::digest(identity.fingerprint())[..8]));
        // Yesterday and a year out, so a small clock skew between two computers still validates.
        params.not_before = date_time_ymd(year, month, day);
        params.not_after = date_time_ymd(end_year, end_month, end_day);

        let cert = params.self_signed(&signing_key)?;
        let certificate_pem = cert.pem();
        let private_pem = pem::encode(&pem::Pem::new("PRIVATE KEY", identity.pkcs8_der()));
        let fingerprint = crate::identity::fingerprint_for_public_key_spki(identity.public_key_spki());
        Ok(Self {
            der: cert.der().clone(),
            private_key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(identity.pkcs8_der().to_vec())),
            private_pem,
            certificate_pem,
            fingerprint,
        })
    }

    /// The certificate chain rustls serves: one self-signed leaf.
    #[must_use]
    pub fn rustls_certificates(&self) -> Vec<CertificateDer<'static>> {
        vec![self.der.clone()]
    }

    /// The private key rustls signs the handshake with, the identity key itself.
    #[must_use]
    pub fn rustls_private_key(&self) -> PrivateKeyDer<'static> {
        self.private_key.clone_key()
    }

    /// The chain in the fallible shape `with_single_cert` callers chain with `?`.
    /// Building one never fails today; the shape saves a caller a second step if it ever can.
    ///
    /// # Errors
    /// None today; the signature mirrors rustls's own builder.
    pub fn certificates(&self) -> Result<Vec<CertificateDer<'static>>, rustls::Error> {
        Ok(self.rustls_certificates())
    }

    /// The private key in the same fallible shape as [`Self::certificates`].
    ///
    /// # Errors
    /// None today; the signature mirrors rustls's own builder.
    pub fn private_key(&self) -> Result<PrivateKeyDer<'static>, rustls::Error> {
        Ok(self.rustls_private_key())
    }

    /// The certificate DER, for storing or showing.
    #[must_use]
    pub fn der(&self) -> &[u8] {
        &self.der
    }

    /// The certificate PEM, for a tool or a config that wants text.
    #[must_use]
    pub fn certificate_pem(&self) -> &str {
        &self.certificate_pem
    }

    /// The private key PEM (PKCS#8 `PRIVATE KEY`), for the same.
    #[must_use]
    pub fn private_key_pem(&self) -> &str {
        &self.private_pem
    }

    /// The key fingerprint this certificate proves; always the identity's.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }
}

fn days_since_epoch() -> Result<i64, CertError> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| rcgen::Error::Time)?;
    Ok(i64::try_from(seconds.as_secs() / 86_400).expect("the epoch's days fit i64"))
}

/// Howard Hinnant's civil-from-days: days since 1970-01-01 to a proleptic Gregorian date.
/// Kept here so the certificate needs no time crate of its own.
fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (i32::try_from(year).expect("a year fits in i32"), u8::try_from(month).expect("a month is 1..=12"), u8::try_from(day).expect("a day is 1..=31"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_is_signed_by_the_identity_key() {
        let identity = Identity::generate();
        let certificate = IdentityCertificate::for_identity(&identity).expect("certificate");
        assert_eq!(certificate.fingerprint(), identity.fingerprint());
        // The SPKI appears exactly once in the certificate: the leaf's own key, not a stray copy.
        let der = certificate.der();
        let spki = identity.public_key_spki();
        let hits = der.windows(spki.len()).filter(|window| *window == spki).count();
        assert_eq!(hits, 1);
        assert_eq!(crate::identity::fingerprint_for_public_key_spki(spki), identity.fingerprint());
    }

    #[test]
    fn rustls_shapes_carry_the_same_key() {
        let identity = Identity::generate();
        let certificate = IdentityCertificate::for_identity(&identity).expect("certificate");
        let chain = certificate.rustls_certificates();
        assert_eq!(chain.len(), 1);
        assert_eq!(chain[0].as_ref(), certificate.der());
        match certificate.rustls_private_key() {
            PrivateKeyDer::Pkcs8(key) => assert_eq!(key.secret_pkcs8_der(), identity.pkcs8_der()),
            other => panic!("expected PKCS#8, got {other:?}"),
        }
        assert!(certificate.certificate_pem().starts_with("-----BEGIN CERTIFICATE-----"));
        assert!(certificate.private_key_pem().starts_with("-----BEGIN PRIVATE KEY-----"));
        assert_eq!(pem::parse(certificate.certificate_pem()).unwrap().contents(), certificate.der());
    }

    #[test]
    fn two_identities_give_certificates_with_different_keys() {
        let one = IdentityCertificate::for_identity(&Identity::generate()).expect("one");
        let two = IdentityCertificate::for_identity(&Identity::generate()).expect("two");
        assert_ne!(one.fingerprint(), two.fingerprint());
    }

    #[test]
    fn civil_dates_are_the_known_ones() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_819), (2027, 1, 1));
    }
}
