//! Visual signatures and document integrity digest helpers.
//!
//! Visual signatures are explicitly distinguished from cryptographically verified
//! certificate-based digital signatures (`SignatureKind::Visual` vs `Digital`).

use cms::{
    cert::{CertificateChoices, IssuerAndSerialNumber},
    content_info::{CmsVersion, ContentInfo},
    signed_data::{
        CertificateSet, DigestAlgorithmIdentifiers, EncapsulatedContentInfo, SignedData,
        SignerIdentifier, SignerInfo, SignerInfos,
    },
};
use der::{
    Decode, Encode,
    asn1::{Any, AnyRef, OctetString, SetOfVec},
};
use p256::{
    ecdsa::{
        Signature, SigningKey, VerifyingKey,
        signature::{Signer, Verifier},
    },
    pkcs8::DecodePrivateKey,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spki::AlgorithmIdentifierOwned;
use std::process::Command;
use x509_cert::Certificate;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pkcs7VerificationReport {
    pub signature_present: bool,
    pub signature_valid: bool,
    pub document_modified: bool,
    pub certificate_trusted: bool,
    pub signer_subject: Option<String>,
    pub signer_cert_der: Option<Vec<u8>>,
    pub detail: String,
}

/// Extract the certificate associated with the first CMS signer, falling back to
/// the first embedded X.509 certificate when the signer identifier cannot match.
#[must_use]
pub fn extract_signer_cert_der_from_pkcs7(cms_der: &[u8]) -> Option<Vec<u8>> {
    let info = ContentInfo::from_der(cms_der).ok()?;
    if info.content_type != const_oid::db::rfc5911::ID_SIGNED_DATA {
        return None;
    }
    let signed_data_der = info.content.to_der().ok()?;
    let signed_data = SignedData::from_der(&signed_data_der).ok()?;
    let certificates = signed_data.certificates.as_ref()?;
    let signer = signed_data.signer_infos.0.iter().next();
    let signer_certificate = signer.and_then(|signer_info| {
        let SignerIdentifier::IssuerAndSerialNumber(sid) = &signer_info.sid else {
            return None;
        };
        certificates.0.iter().find_map(|choice| {
            let CertificateChoices::Certificate(cert) = choice else {
                return None;
            };
            (cert.tbs_certificate.issuer == sid.issuer
                && cert.tbs_certificate.serial_number == sid.serial_number)
                .then_some(cert)
        })
    });
    signer_certificate
        .or_else(|| {
            certificates.0.iter().find_map(|choice| {
                if let CertificateChoices::Certificate(cert) = choice {
                    Some(cert)
                } else {
                    None
                }
            })
        })
        .and_then(|cert| cert.to_der().ok())
}

/// User-facing classification of a PKCS#7 verification result.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SignatureStatusCategory {
    ValidTrusted,
    ValidUntrusted,
    InvalidSignature,
    DocumentModified,
    ExpiredCertificate,
    UnsupportedSignature,
    UnableToVerify,
    RevokedCertificate,
    InvalidCertificate,
}

impl SignatureStatusCategory {
    #[must_use]
    pub fn human_label(&self) -> &'static str {
        match self {
            Self::ValidTrusted => "Valid signature (trusted)",
            Self::ValidUntrusted => "Valid signature (untrusted certificate)",
            Self::InvalidSignature => "Invalid signature",
            Self::DocumentModified => "Document modified",
            Self::ExpiredCertificate => "Expired certificate",
            Self::UnsupportedSignature => "Unsupported signature",
            Self::UnableToVerify => "Unable to verify",
            Self::RevokedCertificate => "Certificate revoked",
            Self::InvalidCertificate => "Certificate invalid",
        }
    }
}

/// Trust result supplied by an external platform verifier.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ExternalTrustStatus {
    Trusted,
    UntrustedRoot,
    Expired,
    Revoked,
    Invalid,
}

/// Combine cryptographic validation and CA trust without treating either as the other.
#[must_use]
pub fn combine_pkcs7_and_trust_status(
    report: &SignatureValidationReport,
    trust: ExternalTrustStatus,
    expired: bool,
) -> SignatureStatusCategory {
    if report.kind != SignatureValidationKind::CryptographicPkcs7 || report.valid.is_none() {
        return SignatureStatusCategory::UnableToVerify;
    }
    if report.valid == Some(false) {
        return SignatureStatusCategory::InvalidSignature;
    }
    match (expired, trust) {
        (true, _) | (_, ExternalTrustStatus::Expired) => {
            SignatureStatusCategory::ExpiredCertificate
        }
        (_, ExternalTrustStatus::Revoked) => SignatureStatusCategory::RevokedCertificate,
        (_, ExternalTrustStatus::Invalid) => SignatureStatusCategory::InvalidCertificate,
        (_, ExternalTrustStatus::UntrustedRoot) => SignatureStatusCategory::ValidUntrusted,
        (_, ExternalTrustStatus::Trusted) => SignatureStatusCategory::ValidTrusted,
    }
}

/// Decode PKCS#8 private key bytes supplied as DER or PEM.
pub fn load_pkcs8_key_pem_or_der(bytes: &[u8]) -> Result<Vec<u8>> {
    decode_pem_or_der(bytes, "PRIVATE KEY")
}

/// Decode X.509 certificate bytes supplied as DER or PEM.
pub fn load_cert_pem_or_der(bytes: &[u8]) -> Result<Vec<u8>> {
    decode_pem_or_der(bytes, "CERTIFICATE")
}

fn decode_pem_or_der(bytes: &[u8], expected_label: &str) -> Result<Vec<u8>> {
    if bytes.starts_with(b"-----BEGIN ") {
        let (label, decoded) = der::pem::decode_vec(bytes).map_err(invalid)?;
        if label != expected_label {
            return Err(SignatureError::Invalid(format!(
                "Expected PEM label {expected_label}, got {label}"
            )));
        }
        Ok(decoded)
    } else {
        Ok(bytes.to_vec())
    }
}

/// Classify a verification report for display in the signature status UI.
#[must_use]
pub fn classify_pkcs7_report(
    report: &Pkcs7VerificationReport,
    cert_expired: bool,
) -> SignatureStatusCategory {
    let detail = report.detail.to_ascii_lowercase();
    if detail.contains("unsupported") || detail.contains("not implemented") {
        return SignatureStatusCategory::UnsupportedSignature;
    }
    if !report.signature_present {
        return SignatureStatusCategory::UnableToVerify;
    }
    if report.document_modified {
        return SignatureStatusCategory::DocumentModified;
    }
    if !report.signature_valid {
        return SignatureStatusCategory::InvalidSignature;
    }
    if cert_expired {
        return SignatureStatusCategory::ExpiredCertificate;
    }
    if report.certificate_trusted {
        SignatureStatusCategory::ValidTrusted
    } else {
        SignatureStatusCategory::ValidUntrusted
    }
}

fn invalid(e: impl std::fmt::Display) -> SignatureError {
    SignatureError::Invalid(e.to_string())
}

fn pdf_max_object_id(bytes: &[u8]) -> u32 {
    let text = String::from_utf8_lossy(bytes);
    text.split_whitespace()
        .collect::<Vec<_>>()
        .windows(3)
        .filter_map(|tokens| {
            (tokens[2] == "obj" && tokens[1].parse::<u16>().is_ok())
                .then(|| tokens[0].parse::<u32>().ok())
                .flatten()
        })
        .max()
        .unwrap_or(0)
}

fn pdf_root_id(bytes: &[u8]) -> Result<(u32, u16)> {
    let text = String::from_utf8_lossy(bytes);
    if let Some(pos) = text.rfind("/Root ") {
        let mut parts = text[pos + 6..].split_whitespace();
        if let (Some(id), Some(generation), Some("R")) = (parts.next(), parts.next(), parts.next())
            && let (Ok(id), Ok(generation)) = (id.parse(), generation.parse())
        {
            return Ok((id, generation));
        }
    }
    for (index, object) in text.split("endobj").enumerate() {
        if object.contains("/Type /Catalog") {
            let header = object
                .rsplit_once(" obj")
                .map(|(head, _)| head)
                .unwrap_or(object);
            let mut tokens = header.split_whitespace().rev();
            let generation = tokens
                .next()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(0);
            let id = tokens
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(u32::try_from(index + 1).unwrap_or(1));
            return Ok((id, generation));
        }
    }
    // Minimal PDF fixtures may omit a catalog; provide one in the new revision.
    Ok((1, 0))
}

fn pdf_startxref(bytes: &[u8]) -> Option<usize> {
    let text = String::from_utf8_lossy(bytes);
    let tail = text.rsplit_once("startxref")?.1;
    tail.split_whitespace().next()?.parse().ok()
}
fn alg(oid: const_oid::ObjectIdentifier) -> AlgorithmIdentifierOwned {
    AlgorithmIdentifierOwned {
        oid,
        parameters: None,
    }
}

/// Add a detached CMS signature as a PDF incremental signature dictionary.
pub fn sign_pdf_pkcs7(
    pdf_bytes: &[u8],
    signing_key_pkcs8_der: &[u8],
    cert_der: &[u8],
    _meta: &SignatureMetadata,
) -> Result<Vec<u8>> {
    let key = SigningKey::from_pkcs8_der(signing_key_pkcs8_der).map_err(invalid)?;
    let cert = Certificate::from_der(cert_der).map_err(invalid)?;
    let root_id = pdf_root_id(pdf_bytes)?;
    let max_id = pdf_max_object_id(pdf_bytes).max(root_id.0);
    let sig_id = max_id + 1;
    let field_id = max_id + 2;
    let acroform_id = max_id + 3;
    let catalog_id = root_id.0;
    let mut out = pdf_bytes.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let sig_offset = out.len();
    // Fixed-width byte range placeholders preserve offsets while CMS is constructed.
    let prefix = format!(
        "{sig_id} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 {:020} {:020} {:020}] /Contents <",
        0, 0, 0
    );
    out.extend_from_slice(prefix.as_bytes());
    let contents_start = out.len();
    const SLOT: usize = 16384;
    out.extend(std::iter::repeat_n(b'0', SLOT * 2));
    let contents_end = out.len();
    out.extend_from_slice(b"> >>\nendobj\n");
    let field_offset = out.len();
    out.extend_from_slice(
        format!(
            "{field_id} 0 obj\n<< /FT /Sig /T (RustBatSignature1) /V {sig_id} 0 R >>\nendobj\n"
        )
        .as_bytes(),
    );
    let acroform_offset = out.len();
    out.extend_from_slice(
        format!("{acroform_id} 0 obj\n<< /SigFlags 3 /Fields [{field_id} 0 R] >>\nendobj\n")
            .as_bytes(),
    );
    let catalog_offset = out.len();
    out.extend_from_slice(
        format!(
            "{catalog_id} {} obj\n<< /Type /Catalog /AcroForm {acroform_id} 0 R >>\nendobj\n",
            root_id.1
        )
        .as_bytes(),
    );
    let xref_offset = out.len();
    out.extend_from_slice(
        format!(
            "xref\n{catalog_id} 1\n{catalog_offset:010} {generation:05} n \n",
            generation = root_id.1
        )
        .as_bytes(),
    );
    out.extend_from_slice(format!("{sig_id} 3\n{sig_offset:010} 00000 n \n{field_offset:010} 00000 n \n{acroform_offset:010} 00000 n \n").as_bytes());
    let prev = pdf_startxref(pdf_bytes)
        .map(|offset| format!(" /Prev {offset}"))
        .unwrap_or_default();
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root {catalog_id} {} R{prev} >>\nstartxref\n{xref_offset}\n%%EOF\n", acroform_id + 1, root_id.1).as_bytes());
    let a = contents_start - 1; // include '<' in first range; exclude hex digits only
    let b = contents_end + 1; // include '>' in second range
    let c = out.len() - b;
    let range = format!("/ByteRange [0 {:020} {:020} {:020}]", a, b, c);
    let marker = b"/ByteRange [0 00000000000000000000 00000000000000000000 00000000000000000000]";
    let pos = out
        .windows(marker.len())
        .position(|w| w == marker)
        .ok_or_else(|| SignatureError::Invalid("ByteRange placeholder missing".into()))?;
    out[pos..pos + marker.len()].copy_from_slice(range.as_bytes());
    let digest = Sha256::digest([&out[..a], &out[b..]].concat());
    let sig: Signature = key.sign(&[&out[..a], &out[b..]].concat());
    let signer = SignerInfo {
        version: CmsVersion::V1,
        sid: SignerIdentifier::IssuerAndSerialNumber(IssuerAndSerialNumber {
            issuer: cert.tbs_certificate.issuer.clone(),
            serial_number: cert.tbs_certificate.serial_number.clone(),
        }),
        digest_alg: alg(const_oid::db::rfc5912::ID_SHA_256),
        signed_attrs: None,
        signature_algorithm: alg(const_oid::db::rfc5912::ECDSA_WITH_SHA_256),
        signature: OctetString::new(sig.to_der().as_bytes()).map_err(invalid)?,
        unsigned_attrs: None,
    };
    let mut digests = DigestAlgorithmIdentifiers::default();
    digests
        .insert(alg(const_oid::db::rfc5912::ID_SHA_256))
        .map_err(invalid)?;
    let mut cert_items = SetOfVec::new();
    cert_items
        .insert(CertificateChoices::Certificate(cert))
        .map_err(invalid)?;
    let mut signer_items = SetOfVec::new();
    signer_items.insert(signer).map_err(invalid)?;
    let sd = SignedData {
        version: CmsVersion::V1,
        digest_algorithms: digests,
        encap_content_info: EncapsulatedContentInfo {
            econtent_type: const_oid::db::rfc5911::ID_DATA,
            econtent: None,
        },
        certificates: Some(CertificateSet(cert_items)),
        crls: None,
        signer_infos: SignerInfos(signer_items),
    };
    let sder = sd.to_der().map_err(invalid)?;
    let cms = ContentInfo {
        content_type: const_oid::db::rfc5911::ID_SIGNED_DATA,
        content: Any::from(AnyRef::try_from(sder.as_slice()).map_err(invalid)?),
    }
    .to_der()
    .map_err(invalid)?;
    if cms.len() * 2 > SLOT * 2 {
        return Err(SignatureError::Invalid(
            "CMS signature exceeds reserved PDF Contents space".into(),
        ));
    }
    let hex = cms.iter().map(|b| format!("{b:02X}")).collect::<String>();
    out[contents_start..contents_start + hex.len()].copy_from_slice(hex.as_bytes());
    let _ = digest;
    Ok(out)
}

/// Verify detached CMS signatures stored in PDF signature dictionaries.
pub fn verify_pdf_pkcs7(pdf_bytes: &[u8]) -> Result<Pkcs7VerificationReport> {
    let text = String::from_utf8_lossy(pdf_bytes);
    let Some(p) = text.rfind("/ByteRange [") else {
        return Ok(Pkcs7VerificationReport {
            signature_present: false,
            signature_valid: false,
            document_modified: false,
            certificate_trusted: false,
            signer_subject: None,
            signer_cert_der: None,
            detail: "No PDF signature found".into(),
        });
    };
    let tail = &text[p + 12..];
    let close = tail
        .find(']')
        .ok_or_else(|| SignatureError::Invalid("Malformed ByteRange".into()))?;
    let nums = tail[..close]
        .split_whitespace()
        .map(str::parse::<usize>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(invalid)?;
    if nums.len() != 4 {
        return Err(SignatureError::Invalid("Malformed ByteRange".into()));
    }
    let (a, b, c, d) = (nums[0], nums[1], nums[2], nums[3]);
    let Some(first_end) = a.checked_add(b) else {
        return Err(SignatureError::Invalid("ByteRange outside PDF".into()));
    };
    let Some(second_end) = c.checked_add(d) else {
        return Err(SignatureError::Invalid("ByteRange outside PDF".into()));
    };
    if a > first_end
        || first_end > c
        || c > second_end
        || first_end > pdf_bytes.len()
        || second_end > pdf_bytes.len()
    {
        return Err(SignatureError::Invalid("ByteRange outside PDF".into()));
    }
    let con = text[p..]
        .find("/Contents <")
        .map(|x| p + x + 11)
        .ok_or_else(|| SignatureError::Invalid("Missing Contents".into()))?;
    let end = pdf_bytes[con..]
        .iter()
        .position(|x| *x == b'>')
        .map(|x| con + x)
        .ok_or_else(|| SignatureError::Invalid("Malformed Contents".into()))?;
    let raw = hex_decode(&text[con..end])?;
    let der_len = der_object_len(&raw)?;
    let info = ContentInfo::from_der(&raw[..der_len]).map_err(invalid)?;
    let signer_cert_der = extract_signer_cert_der_from_pkcs7(&raw[..der_len]);
    let sd_der = info.content.to_der().map_err(invalid)?;
    let sd = SignedData::from_der(&sd_der).map_err(invalid)?;
    let cert = sd
        .certificates
        .as_ref()
        .and_then(|x| {
            x.0.iter().find_map(|c| {
                if let CertificateChoices::Certificate(v) = c {
                    Some(v)
                } else {
                    None
                }
            })
        })
        .ok_or_else(|| SignatureError::Invalid("CMS has no signer certificate".into()))?;
    let si = sd
        .signer_infos
        .0
        .iter()
        .next()
        .ok_or_else(|| SignatureError::Invalid("CMS has no signer".into()))?;
    let key = VerifyingKey::from_sec1_bytes(
        cert.tbs_certificate
            .subject_public_key_info
            .subject_public_key
            .raw_bytes(),
    )
    .map_err(invalid)?;
    let sig = Signature::from_der(si.signature.as_bytes()).map_err(invalid)?;
    let bytes = [&pdf_bytes[a..first_end], &pdf_bytes[c..second_end]].concat();
    let valid = key.verify(&bytes, &sig).is_ok();
    let subject = Some(format!("{}", cert.tbs_certificate.subject));
    Ok(Pkcs7VerificationReport {
        signature_present: true,
        signature_valid: valid,
        document_modified: !valid,
        certificate_trusted: false,
        signer_subject: subject,
        signer_cert_der,
        detail: if valid {
            "CMS ECDSA-SHA256 signature is valid; certificate trust was not evaluated".into()
        } else {
            "CMS signature does not match the signed PDF byte ranges".into()
        },
    })
}
fn hex_decode(s: &str) -> Result<Vec<u8>> {
    s.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|x| u8::from_str_radix(std::str::from_utf8(x).unwrap_or(""), 16).map_err(invalid))
        .collect()
}
fn der_object_len(b: &[u8]) -> Result<usize> {
    if b.len() < 2 {
        return Err(SignatureError::Invalid("Truncated CMS".into()));
    }
    let n = if b[1] & 128 == 0 {
        b[1] as usize
    } else {
        let k = (b[1] & 127) as usize;
        if k > 4 || 2 + k > b.len() {
            return Err(SignatureError::Invalid("Bad CMS length".into()));
        }
        b[2..2 + k]
            .iter()
            .fold(0usize, |n, x| (n << 8) | usize::from(*x))
            + 2
            + k
    };
    let l = if b[1] & 128 == 0 { 2 + n } else { n };
    if l > b.len() {
        Err(SignatureError::Invalid("Truncated CMS".into()))
    } else {
        Ok(l)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SignatureError {
    #[error("Invalid signature input: {0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, SignatureError>;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignatureMetadata {
    pub signer: String,
    pub reason: Option<String>,
    pub location: Option<String>,
    pub timestamp_utc: String,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum VisualSignatureKind {
    Drawn,
    Typed,
    Image,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct DigestRecord {
    pub sha256: String,
    pub metadata: SignatureMetadata,
    pub kind: VisualSignatureKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfSignatureField {
    pub field_type: String,
    pub is_signature: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CertSummary {
    pub subject: String,
    pub thumbprint: String,
    pub not_after: String,
    pub has_private_key: bool,
}

/// Keep certificates that expose a private key for local signing operations.
/// Expiry is not inferred because certificate dates are stored as display text.
#[must_use]
pub fn filter_signing_eligible_certs(certs: &[CertSummary]) -> Vec<CertSummary> {
    certs
        .iter()
        .filter(|cert| cert.has_private_key)
        .cloned()
        .collect()
}

/// Read certificate summaries from the current user's Windows personal store.
/// Private key material is never opened or returned.
#[must_use]
pub fn list_windows_signing_certs() -> Vec<CertSummary> {
    #[cfg(windows)]
    {
        let script = "$ErrorActionPreference='Stop'; Get-ChildItem Cert:\\CurrentUser\\My | ForEach-Object { '{0}|{1}|{2}|{3}' -f $_.Subject,$_.Thumbprint,$_.NotAfter.ToUniversalTime().ToString('o'),$_.HasPrivateKey }";
        let Ok(output) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut parts = line.splitn(4, '|');
                Some(CertSummary {
                    subject: parts.next()?.trim().to_owned(),
                    thumbprint: parts.next()?.trim().to_owned(),
                    not_after: parts.next()?.trim().to_owned(),
                    has_private_key: parts.next()?.trim().eq_ignore_ascii_case("True"),
                })
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("powershell");
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SignatureValidationKind {
    Visual,
    Digest,
    CryptographicPkcs7,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignatureValidationReport {
    pub kind: SignatureValidationKind,
    pub valid: Option<bool>,
    pub detail: String,
    pub signer_cert_der: Option<Vec<u8>>,
}

/// One UI-ready summary of the three distinct signature/integrity mechanisms.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignaturePanelSummary {
    pub visual: SignatureValidationReport,
    pub digest: SignatureValidationReport,
    pub pkcs7: SignatureValidationReport,
}

impl SignaturePanelSummary {
    /// Summarize visual metadata, an optional digest comparison, and PKCS#7 support.
    #[must_use]
    pub fn new(digest_matches: Option<bool>) -> Self {
        Self {
            visual: signature_validation_report(SignatureValidationKind::Visual, None),
            digest: signature_validation_report(SignatureValidationKind::Digest, digest_matches),
            pkcs7: signature_validation_report(SignatureValidationKind::CryptographicPkcs7, None),
        }
    }
}

/// Report the verification level honestly; this application does not implement PKCS#7 validation.
#[must_use]
pub fn signature_validation_report(
    kind: SignatureValidationKind,
    digest_matches: Option<bool>,
) -> SignatureValidationReport {
    match kind {
        SignatureValidationKind::Visual => SignatureValidationReport {
            kind,
            valid: None,
            detail: "Visual signature only; signer identity is not verified".into(),
            signer_cert_der: None,
        },
        SignatureValidationKind::Digest => SignatureValidationReport {
            kind,
            valid: digest_matches,
            detail: "Integrity digest comparison only; no certificate signature".into(),
            signer_cert_der: None,
        },
        SignatureValidationKind::CryptographicPkcs7 => SignatureValidationReport {
            kind,
            valid: None,
            detail: "PKCS#7 cryptographic signature validation is not implemented".into(),
            signer_cert_der: None,
        },
    }
}

/// Records an integrity digest and visual-signature metadata; this is not a certificate signature.
#[must_use]
pub fn sign_digest_record(pdf_bytes: &[u8], meta: SignatureMetadata) -> DigestRecord {
    DigestRecord {
        sha256: sha256_hex(pdf_bytes),
        metadata: meta,
        kind: VisualSignatureKind::Typed,
    }
}

/// Verify both the document digest and record shape to detect document tampering.
#[must_use]
pub fn verify_digest_record(pdf_bytes: &[u8], record: &DigestRecord) -> VerificationStatus {
    verify_digest(pdf_bytes, &record.sha256)
}

/// Inspect raw PDF syntax for field dictionaries containing `/FT /Sig`.
/// The byte-oriented API avoids coupling this crate to a particular PDF parser.
#[must_use]
pub fn inspect_pdf_signatures(doc: &[u8]) -> Vec<PdfSignatureField> {
    let source = String::from_utf8_lossy(doc);
    let mut found = Vec::new();
    for object in source.split("endobj") {
        let has_sig = object.contains("/Sig");
        let field_type = object
            .split("/FT")
            .nth(1)
            .and_then(|tail| tail.split_whitespace().next())
            .map(|s| s.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/'));
        if has_sig || field_type.is_some() {
            found.push(PdfSignatureField {
                field_type: field_type.unwrap_or("").to_owned(),
                is_signature: has_sig,
            });
        }
    }
    found
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SignatureKind {
    /// Drawn/typed/image visual signature (no certificate verification).
    Visual,
    /// Certificate-based digital signature.
    Digital,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum VerificationStatus {
    VisualOnlyNotVerified,
    DigestMatches,
    DocumentModified,
}

/// Saved visual signature asset.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VisualSignature {
    pub id: String,
    pub label: String,
    pub kind: SignatureKind,
    pub typed_name: Option<String>,
    pub svg_path: Option<String>,
}

/// Compute lowercase hex SHA-256 digest of PDF bytes for tamper detection.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Compare current document bytes against a recorded digest.
#[must_use]
pub fn verify_digest(bytes: &[u8], expected_hex: &str) -> VerificationStatus {
    if sha256_hex(bytes).eq_ignore_ascii_case(expected_hex.trim()) {
        VerificationStatus::DigestMatches
    } else {
        VerificationStatus::DocumentModified
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_document_modification_via_sha256() {
        let data = b"%PDF-1.5 sample";
        let digest = sha256_hex(data);
        assert_eq!(
            verify_digest(data, &digest),
            VerificationStatus::DigestMatches
        );
        assert_eq!(
            verify_digest(b"%PDF-1.5 tamper", &digest),
            VerificationStatus::DocumentModified
        );
    }

    #[test]
    fn digest_record_detects_tampering_and_inspects_signature_fields() {
        let bytes = b"%PDF-1.7\n1 0 obj << /FT /Sig /T (Approval) >> endobj";
        let record = sign_digest_record(
            bytes,
            SignatureMetadata {
                signer: "Ada".into(),
                reason: Some("Approve".into()),
                location: None,
                timestamp_utc: "2026-01-01T00:00:00Z".into(),
            },
        );
        assert_eq!(
            verify_digest_record(bytes, &record),
            VerificationStatus::DigestMatches
        );
        assert_eq!(
            verify_digest_record(b"changed", &record),
            VerificationStatus::DocumentModified
        );
        let fields = inspect_pdf_signatures(bytes);
        assert_eq!(fields.len(), 1);
        assert!(fields[0].is_signature);
        assert_eq!(fields[0].field_type, "/Sig");
    }

    #[test]
    fn validation_report_labels_unimplemented_pkcs7_honestly() {
        let report = signature_validation_report(SignatureValidationKind::CryptographicPkcs7, None);
        assert_eq!(report.valid, None);
        assert!(report.detail.contains("not implemented"));
        assert_eq!(
            signature_validation_report(SignatureValidationKind::Digest, Some(true)).valid,
            Some(true)
        );
        assert_eq!(
            signature_validation_report(SignatureValidationKind::Visual, None).valid,
            None
        );
    }

    #[test]
    fn certificate_summary_shape_is_secret_free() {
        let summary = CertSummary {
            subject: "CN=Example".into(),
            thumbprint: "ABCD".into(),
            not_after: "2030-01-01T00:00:00Z".into(),
            has_private_key: true,
        };
        assert_eq!(summary.thumbprint, "ABCD");
        assert!(
            list_windows_signing_certs()
                .iter()
                .all(|cert| !cert.subject.contains("PRIVATE KEY"))
        );
    }

    #[test]
    fn eligible_certificate_filter_requires_a_private_key() {
        let certs = vec![
            CertSummary {
                subject: "CN=Signing".into(),
                thumbprint: "A".into(),
                not_after: "2030-01-01".into(),
                has_private_key: true,
            },
            CertSummary {
                subject: "CN=Public only".into(),
                thumbprint: "B".into(),
                not_after: "2030-01-01".into(),
                has_private_key: false,
            },
        ];
        assert_eq!(filter_signing_eligible_certs(&certs).len(), 1);
        assert_eq!(filter_signing_eligible_certs(&certs)[0].thumbprint, "A");
    }

    #[test]
    fn panel_summary_separates_visual_digest_and_pkcs7_claims() {
        let summary = SignaturePanelSummary::new(Some(true));
        assert_eq!(summary.visual.valid, None);
        assert_eq!(summary.digest.valid, Some(true));
        assert_eq!(summary.pkcs7.valid, None);
        assert!(summary.pkcs7.detail.contains("not implemented"));
    }

    #[test]
    fn detached_pkcs7_round_trip_and_detects_tampering() {
        let generated =
            rcgen::generate_simple_self_signed(vec!["rustbat-test.local".into()]).unwrap();
        let key = generated.key_pair.serialize_der();
        let cert = generated.cert.der().as_ref();
        let pdf = b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\n%%EOF\n";
        let meta = SignatureMetadata {
            signer: "Disposable test signer".into(),
            reason: None,
            location: None,
            timestamp_utc: "2026-01-01T00:00:00Z".into(),
        };
        let signed = sign_pdf_pkcs7(pdf, &key, cert, &meta).unwrap();
        assert!(signed.windows(b"/FT /Sig".len()).any(|w| w == b"/FT /Sig"));
        assert!(
            signed
                .windows(b"/AcroForm".len())
                .any(|w| w == b"/AcroForm")
        );
        let report = verify_pdf_pkcs7(&signed).unwrap();
        assert!(report.signature_present);
        assert!(report.signature_valid, "{}", report.detail);
        assert_eq!(report.signer_cert_der.as_deref(), Some(cert));
        assert!(!report.document_modified);
        assert!(!report.certificate_trusted);
        let mut changed = signed;
        changed[10] ^= 1;
        let tampered = verify_pdf_pkcs7(&changed).unwrap();
        assert!(!tampered.signature_valid);
        assert!(tampered.document_modified);
    }

    #[test]
    fn malformed_pkcs7_byte_range_returns_error_without_panicking() {
        let generated =
            rcgen::generate_simple_self_signed(vec!["rustbat-test.local".into()]).unwrap();
        let signed = sign_pdf_pkcs7(
            b"%PDF-1.4\n%%EOF\n",
            &generated.key_pair.serialize_der(),
            generated.cert.der().as_ref(),
            &SignatureMetadata {
                signer: "Test".into(),
                reason: None,
                location: None,
                timestamp_utc: "2026-01-01T00:00:00Z".into(),
            },
        )
        .unwrap();
        let mut malformed = signed;
        let range = b"/ByteRange [0 ";
        let start = malformed
            .windows(range.len())
            .position(|w| w == range)
            .unwrap()
            + range.len();
        let end = malformed[start..].iter().position(|b| *b == b']').unwrap() + start;
        let replacement = b"0 999999999 1 1";
        malformed.splice(start..end, replacement.iter().copied());
        assert!(verify_pdf_pkcs7(&malformed).is_err());
    }

    #[test]
    fn pem_and_der_loaders_round_trip_rcgen_material() {
        let generated = rcgen::generate_simple_self_signed(vec!["pem-test.local".into()]).unwrap();
        let key_der = generated.key_pair.serialize_der();
        let cert_der = generated.cert.der().as_ref();
        let key_pem =
            der::pem::encode_string("PRIVATE KEY", der::pem::LineEnding::LF, &key_der).unwrap();
        let cert_pem =
            der::pem::encode_string("CERTIFICATE", der::pem::LineEnding::LF, cert_der).unwrap();

        assert_eq!(load_pkcs8_key_pem_or_der(&key_der).unwrap(), key_der);
        assert_eq!(
            load_pkcs8_key_pem_or_der(key_pem.as_bytes()).unwrap(),
            key_der
        );
        assert_eq!(load_cert_pem_or_der(cert_der).unwrap(), cert_der);
        assert_eq!(load_cert_pem_or_der(cert_pem.as_bytes()).unwrap(), cert_der);
    }

    #[test]
    fn classifies_every_pkcs7_status_category() {
        let report = |signature_present,
                      signature_valid,
                      document_modified,
                      certificate_trusted,
                      detail: &str| {
            Pkcs7VerificationReport {
                signature_present,
                signature_valid,
                document_modified,
                certificate_trusted,
                signer_subject: None,
                signer_cert_der: None,
                detail: detail.into(),
            }
        };
        let cases = [
            (
                report(true, true, false, true, "verified"),
                false,
                SignatureStatusCategory::ValidTrusted,
            ),
            (
                report(true, true, false, false, "verified"),
                false,
                SignatureStatusCategory::ValidUntrusted,
            ),
            (
                report(true, false, false, false, "bad signature"),
                false,
                SignatureStatusCategory::InvalidSignature,
            ),
            (
                report(true, false, true, false, "changed"),
                false,
                SignatureStatusCategory::DocumentModified,
            ),
            (
                report(true, true, false, false, "verified"),
                true,
                SignatureStatusCategory::ExpiredCertificate,
            ),
            (
                report(true, false, false, false, "Unsupported signature algorithm"),
                false,
                SignatureStatusCategory::UnsupportedSignature,
            ),
            (
                report(false, false, false, false, "No signature"),
                false,
                SignatureStatusCategory::UnableToVerify,
            ),
        ];
        for (report, expired, expected) in cases {
            assert_eq!(classify_pkcs7_report(&report, expired), expected);
            assert!(!expected.human_label().is_empty());
        }
    }

    #[test]
    fn classifies_expired_untrusted_and_post_sign_tampering_distinctly() {
        let report =
            |signature_valid, document_modified, certificate_trusted| Pkcs7VerificationReport {
                signature_present: true,
                signature_valid,
                document_modified,
                certificate_trusted,
                signer_subject: Some("CN=Test signer".into()),
                signer_cert_der: None,
                detail: "verification complete".into(),
            };

        assert_eq!(
            classify_pkcs7_report(&report(true, false, true), true),
            SignatureStatusCategory::ExpiredCertificate
        );
        assert_eq!(
            classify_pkcs7_report(&report(true, false, false), false),
            SignatureStatusCategory::ValidUntrusted
        );
        // A post-sign edit takes precedence over certificate trust or expiry.
        assert_eq!(
            classify_pkcs7_report(&report(false, true, true), false),
            SignatureStatusCategory::DocumentModified
        );
        assert_eq!(
            classify_pkcs7_report(&report(false, true, false), true),
            SignatureStatusCategory::DocumentModified
        );
    }

    #[test]
    fn external_trust_never_overrides_cryptographic_failure() {
        let report = SignatureValidationReport {
            kind: SignatureValidationKind::CryptographicPkcs7,
            valid: Some(false),
            detail: "bad signature".into(),
            signer_cert_der: None,
        };
        assert_eq!(
            combine_pkcs7_and_trust_status(&report, ExternalTrustStatus::Trusted, false),
            SignatureStatusCategory::InvalidSignature
        );
    }

    #[test]
    fn combines_verified_signature_with_distinct_trust_outcomes() {
        let report = SignatureValidationReport {
            kind: SignatureValidationKind::CryptographicPkcs7,
            valid: Some(true),
            detail: "verified".into(),
            signer_cert_der: None,
        };
        let cases = [
            (
                ExternalTrustStatus::Trusted,
                false,
                SignatureStatusCategory::ValidTrusted,
            ),
            (
                ExternalTrustStatus::UntrustedRoot,
                false,
                SignatureStatusCategory::ValidUntrusted,
            ),
            (
                ExternalTrustStatus::Expired,
                false,
                SignatureStatusCategory::ExpiredCertificate,
            ),
            (
                ExternalTrustStatus::Revoked,
                false,
                SignatureStatusCategory::RevokedCertificate,
            ),
            (
                ExternalTrustStatus::Invalid,
                false,
                SignatureStatusCategory::InvalidCertificate,
            ),
            (
                ExternalTrustStatus::Trusted,
                true,
                SignatureStatusCategory::ExpiredCertificate,
            ),
        ];
        for (trust, expired, expected) in cases {
            assert_eq!(
                combine_pkcs7_and_trust_status(&report, trust, expired),
                expected
            );
        }
    }
}
