//! Game certificates that do not pass the normal check. Explains why, and
//! remembers the exact certificate a player chose to trust for one address.
//! The list is kept next to the SSH host keys, outside every profile.
use crate::{host_dir, storage::regular};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_rustls::rustls::{
    self,
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor, verify_server_name, WebPkiServerVerifier,
    },
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
    DigitallySignedStruct, RootCertStore, SignatureScheme,
};

/// SHA-256 of the whole certificate.
pub(crate) type Fingerprint = [u8; 32];

const LIST_LIMIT: u64 = 1024 * 1024;

fn colons(fingerprint: &Fingerprint) -> String {
    let pairs: Vec<_> = fingerprint.iter().map(|b| format!("{b:02X}")).collect();
    pairs.join(":")
}

/// Trust never reaches another host or another port of the same host.
fn address(host: &str, port: u16) -> String {
    let host = host.to_ascii_lowercase();
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Why a certificate was refused. Holds no text that the server wrote.
#[derive(Clone, Debug)]
pub(crate) struct Refused {
    pub address: String,
    pub reasons: Vec<String>,
    pub fingerprint: Fingerprint,
    /// First and last day, or None if the certificate does not say.
    pub dates: Option<(String, String)>,
    /// The player trusts another certificate for this address.
    changed: bool,
    /// The list of trusted certificates could not be read.
    unreadable: bool,
    /// The certificate is sound enough to prove who holds its key.
    usable: bool,
}

impl Refused {
    pub fn can_be_trusted(&self) -> bool {
        self.usable && !self.changed && !self.unreadable
    }
    pub fn shown_fingerprint(&self) -> String {
        colons(&self.fingerprint)
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.changed {
            write!(
                f,
                "The certificate of {} has changed. It is not the one you trusted",
                self.address
            )?;
        } else {
            write!(f, "The certificate of {} could not be confirmed", self.address)?;
        }
        writeln!(f, ", so nothing was sent to the game.")?;
        for reason in &self.reasons {
            writeln!(f, "- {reason}")?;
        }
        if let Some((from, until)) = &self.dates {
            writeln!(f, "Valid from {from} to {until}")?;
        }
        write!(f, "SHA-256 fingerprint: {}", self.shown_fingerprint())?;
        if self.changed {
            write!(
                f,
                "\nThe game may have renewed it, or somebody may be posing as the game. Ask the game's staff. \
                 If it is right, remove the old trusted certificate and open the game again."
            )?;
        } else if self.unreadable {
            write!(f, "\nThe list of trusted certificates could not be read.")?;
        }
        Ok(())
    }
}
impl std::error::Error for Refused {}

fn list(home: &Path) -> io::Result<PathBuf> {
    Ok(host_dir::open(home, "ssh")?.join("trusted_certificates"))
}

fn parse(file: &File) -> io::Result<Vec<(String, Fingerprint)>> {
    let mut text = String::new();
    file.take(LIST_LIMIT + 1).read_to_string(&mut text)?;
    let broken = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the list of trusted certificates is damaged",
        )
    };
    if text.len() as u64 > LIST_LIMIT {
        return Err(broken());
    }
    text.lines()
        .map(|line| {
            let (address, hex) = line.split_once(' ')?;
            if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let mut fingerprint = [0; 32];
            for (byte, at) in fingerprint.iter_mut().zip((0..).step_by(2)) {
                *byte = u8::from_str_radix(&hex[at..at + 2], 16).ok()?;
            }
            Some((address.to_owned(), fingerprint))
        })
        .collect::<Option<_>>()
        .ok_or_else(broken)
}

fn trusted(home: &Path) -> io::Result<Vec<(String, Fingerprint)>> {
    match regular(&list(home)?, false) {
        Ok(file) => {
            file.lock_shared()?;
            parse(&file)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e),
    }
}

fn pinned(home: &Path, address: &str) -> io::Result<Option<Fingerprint>> {
    let mut all = trusted(home)?.into_iter();
    Ok(all.find(|(a, _)| a == address).map(|(_, fingerprint)| fingerprint))
}

/// Only for a certificate that the player approved and that then connected.
pub(crate) fn trust(home: &Path, address: &str, fingerprint: &Fingerprint) -> io::Result<()> {
    let mut file = regular(&list(home)?, true)?;
    file.lock()?;
    // Another process may have answered the same question meanwhile.
    match parse(&file)?.into_iter().find(|(a, _)| a == address) {
        Some((_, known)) if known == *fingerprint => return Ok(()),
        Some(_) => {
            return Err(io::Error::other(
                "another certificate is already trusted for this address",
            ))
        }
        None => {}
    }
    file.seek(io::SeekFrom::End(0))?;
    let hex: String = fingerprint.iter().map(|b| format!("{b:02x}")).collect();
    file.write_all(format!("{address} {hex}\n").as_bytes())?;
    file.sync_data()
}

fn forget(home: &Path, address: &str) -> io::Result<bool> {
    let mut file = match regular(&list(home)?, false) {
        Ok(_) => regular(&list(home)?, true)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    file.lock()?;
    let all = parse(&file)?;
    let mut kept = String::new();
    for (known, fingerprint) in all.iter().filter(|(known, _)| known != address) {
        let hex: String = fingerprint.iter().map(|b| format!("{b:02x}")).collect();
        kept.push_str(&format!("{known} {hex}\n"));
    }
    file.set_len(0)?;
    file.rewind()?;
    file.write_all(kept.as_bytes())?;
    file.sync_data()?;
    Ok(all.iter().any(|(known, _)| known == address))
}

/// `--trusted-certificates` and `--forget-certificate HOST PORT`.
pub(super) fn manage(args: &[std::ffi::OsString]) -> crate::Result<()> {
    // No profile is involved, so there is none that could hold the list.
    let home = Path::new("");
    let args: Vec<_> = args.iter().map(|arg| arg.to_str()).collect();
    match args.as_slice() {
        [Some("--trusted-certificates")] => {
            for (address, fingerprint) in trusted(home)? {
                println!("{address} {}", colons(&fingerprint));
            }
            Ok(())
        }
        [Some("--forget-certificate"), Some(host), Some(port)] => {
            let port = port.parse().map_err(|_| "expected a port between 1 and 65535")?;
            let address = address(host, port);
            if forget(home, &address)? {
                println!("Removed the trusted certificate of {address}.");
                Ok(())
            } else {
                Err("No certificate is trusted for this address".into())
            }
        }
        _ => Err("expected --trusted-certificates or --forget-certificate HOST PORT".into()),
    }
}

/// The normal check first. Only a certificate that fails it is compared with
/// the one the player trusts. The server must always prove that it holds the
/// certificate's key, because a certificate itself is public.
#[derive(Debug)]
pub(crate) struct Verifier {
    normal: Arc<WebPkiServerVerifier>,
    roots: Arc<RootCertStore>,
    provider: Arc<CryptoProvider>,
    home: PathBuf,
    address: String,
    /// Just approved by the player and not saved yet.
    approved: Option<Fingerprint>,
    refused: Mutex<Option<Refused>>,
}

impl Verifier {
    pub fn new(
        roots: RootCertStore,
        provider: Arc<CryptoProvider>,
        (home, host, port): (&Path, &str, u16),
        approved: Option<Fingerprint>,
    ) -> crate::Result<Self> {
        let roots = Arc::new(roots);
        Ok(Self {
            normal: WebPkiServerVerifier::builder_with_provider(roots.clone(), provider.clone()).build()?,
            roots,
            provider,
            home: home.to_owned(),
            address: address(host, port),
            approved,
            refused: Mutex::new(None),
        })
    }

    pub fn take_refusal(&self) -> Option<Refused> {
        self.refused.lock().unwrap().take()
    }

    fn explain(
        &self,
        certificate: &CertificateDer,
        intermediates: &[CertificateDer],
        name: &ServerName,
        now: UnixTime,
    ) -> (Vec<String>, Option<(String, String)>, bool) {
        let mut reasons = vec![];
        let facts = Facts::read(certificate);
        let parsed = ParsedCertificate::try_from(certificate);
        if let Ok(parsed) = &parsed {
            // The dates have their own reason, so check the issuer inside them.
            let time = facts.as_ref().map_or(now.as_secs(), |facts| {
                now.as_secs().min(facts.until.seconds).max(facts.from.seconds)
            });
            let time = UnixTime::since_unix_epoch(std::time::Duration::from_secs(time));
            let algorithms = self.provider.signature_verification_algorithms.all;
            if verify_server_cert_signed_by_trust_anchor(parsed, &self.roots, intermediates, time, algorithms).is_err()
            {
                reasons.push(if facts.as_ref().is_some_and(|facts| facts.own_issuer) {
                    "It is self-signed: the server made it itself, so nobody else confirms who runs the server.".into()
                } else {
                    "This computer does not know the organization that issued it.".into()
                });
            }
            if verify_server_name(parsed, name).is_err() {
                reasons.push("It was made for a different address.".into());
            }
        }
        if let Some(facts) = &facts {
            if now.as_secs() > facts.until.seconds {
                reasons.push("It has expired.".into());
            } else if now.as_secs() < facts.from.seconds {
                reasons.push("It is not valid yet. Check this computer's date.".into());
            }
        }
        if reasons.is_empty() {
            reasons.push("It does not follow the rules for certificates.".into());
        }
        let dates = facts.map(|facts| (facts.from.day, facts.until.day));
        (reasons, dates, parsed.is_ok())
    }
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        certificate: &CertificateDer,
        intermediates: &[CertificateDer],
        name: &ServerName,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let error = match self
            .normal
            .verify_server_cert(certificate, intermediates, name, ocsp, now)
        {
            Err(error @ rustls::Error::InvalidCertificate(_)) => error,
            other => return other,
        };
        let fingerprint: Fingerprint = Sha256::digest(certificate).into();
        let pin = pinned(&self.home, &self.address);
        if matches!(pin, Ok(Some(pin)) if pin == fingerprint) {
            return Ok(ServerCertVerified::assertion());
        }
        if matches!(pin, Ok(None)) && self.approved == Some(fingerprint) {
            return Ok(ServerCertVerified::assertion());
        }
        let (reasons, dates, usable) = self.explain(certificate, intermediates, name, now);
        *self.refused.lock().unwrap() = Some(Refused {
            address: self.address.clone(),
            reasons,
            fingerprint,
            dates,
            changed: matches!(pin, Ok(Some(_))),
            unreadable: pin.is_err(),
            usable,
        });
        Err(error)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.normal.verify_tls12_signature(message, certificate, signature)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.normal.verify_tls13_signature(message, certificate, signature)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.normal.supported_verify_schemes()
    }
}

struct Moment {
    seconds: u64,
    day: String,
}

/// The few fields that rustls does not expose.
struct Facts {
    from: Moment,
    until: Moment,
    own_issuer: bool,
}

/// Splits the next DER value off `rest`.
fn der<'a>(rest: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
    let (&[tag, first], mut tail) = rest.split_first_chunk::<2>()?;
    let mut length = usize::from(first);
    if first & 0x80 != 0 {
        let count = usize::from(first & 0x7f);
        if !(1..=3).contains(&count) {
            return None;
        }
        let (bytes, after) = tail.split_at_checked(count)?;
        length = bytes.iter().fold(0, |n, &b| n << 8 | usize::from(b));
        tail = after;
    }
    let (value, after) = tail.split_at_checked(length)?;
    *rest = after;
    Some((tag, value))
}

impl Facts {
    fn read(certificate: &[u8]) -> Option<Self> {
        const SEQUENCE: u8 = 0x30;
        const VERSION: u8 = 0xa0;
        let mut rest = certificate;
        let sequence = |rest: &mut _| der(rest).filter(|v| v.0 == SEQUENCE).map(|v| v.1);
        let mut signed = sequence(&mut rest)?;
        let mut fields = sequence(&mut signed)?;
        // The version is optional. The serial number and algorithm follow.
        if der(&mut fields)?.0 == VERSION {
            der(&mut fields)?;
        }
        sequence(&mut fields)?;
        let issuer = sequence(&mut fields)?;
        let mut validity = sequence(&mut fields)?;
        let subject = sequence(&mut fields)?;
        Some(Self {
            from: Moment::read(der(&mut validity)?)?,
            until: Moment::read(der(&mut validity)?)?,
            own_issuer: issuer == subject,
        })
    }
}

impl Moment {
    /// YYMMDDhhmmssZ or YYYYMMDDhhmmssZ.
    fn read((tag, text): (u8, &[u8])) -> Option<Self> {
        let digits = text.strip_suffix(b"Z")?;
        let size = match (tag, digits.len()) {
            (0x17, 12) => 2,
            (0x18, 14) => 4,
            _ => return None,
        };
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let number = |digits: &[u8]| digits.iter().fold(0, |n, b| n * 10 + u64::from(b - b'0'));
        let (year, rest) = digits.split_at(size);
        let year = match number(year) {
            short if size == 2 => short + if short < 50 { 2000 } else { 1900 },
            year => year,
        };
        let mut parts = rest.chunks(2).map(number);
        let mut next = || parts.next();
        let (month, day, hour, minute, second) = (next()?, next()?, next()?, next()?, next()?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        // Days since 1970 with years that start in March, so that the leap day
        // comes last. A date before 1970 counts as 1970.
        let (y, m) = if month > 2 {
            (year, month - 3)
        } else {
            (year.checked_sub(1)?, month + 9)
        };
        let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day;
        let seconds = days.saturating_sub(719_469) * 86_400 + hour * 3600 + minute * 60 + second;
        Some(Self {
            seconds,
            day: format!("{year:04}-{month:02}-{day:02}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_dates_and_the_issuer() {
        let mut params = rcgen::CertificateParams::new(vec!["game.example".into()]).unwrap();
        params.not_before = rcgen::date_time_ymd(2024, 2, 29);
        params.not_after = rcgen::date_time_ymd(2051, 3, 1);
        let key = rcgen::KeyPair::generate().unwrap();
        let der = params.self_signed(&key).unwrap().der().to_vec();
        let facts = Facts::read(&der).unwrap();
        assert!(facts.own_issuer);
        // date -u -d DATE +%s
        assert_eq!(
            (facts.from.day.as_str(), facts.from.seconds),
            ("2024-02-29", 1_709_164_800)
        );
        assert_eq!(
            (facts.until.day.as_str(), facts.until.seconds),
            ("2051-03-01", 2_561_241_600)
        );
        for end in 0..der.len() {
            let _ = Facts::read(&der[..end]);
        }
        assert!(Facts::read(b"").is_none());
    }

    #[test]
    fn trust_is_for_one_address_and_can_be_removed() {
        let config = tempfile::tempdir().unwrap();
        let file = config.path().join("list");
        std::fs::write(&file, format!("a.example:1 {}\n", "0a".repeat(32))).unwrap();
        assert_eq!(
            parse(&File::open(&file).unwrap()).unwrap(),
            [("a.example:1".to_owned(), [10; 32])]
        );
        for damaged in ["a.example:1", "a.example:1 0a", &format!("a:1 {}", "+a".repeat(32))] {
            std::fs::write(&file, damaged).unwrap();
            assert!(parse(&File::open(&file).unwrap()).is_err());
        }
        assert_eq!(address("Game.Example", 4000), "game.example:4000");
        assert_eq!(address("::1", 4000), "[::1]:4000");
    }
}
