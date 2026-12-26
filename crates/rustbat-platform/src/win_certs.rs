//! Read-only Windows certificate-store inspection and CA trust-chain verification.
//!
//! Uses Win32 CryptoAPI (`CertCreateCertificateContext`, `CertGetCertificateChain`,
//! `CertVerifyCertificateChainPolicy`, `CertOpenSystemStoreW`). Never exports private keys.

use crate::{PlatformError, Result};
use windows::Win32::Foundation::{FILETIME, GetLastError};
use windows::Win32::Security::Cryptography::{
    BCRYPT_PAD_PKCS1, BCRYPT_PKCS1_PADDING_INFO, CERT_CHAIN_PARA, CERT_CHAIN_POLICY_BASE,
    CERT_CHAIN_POLICY_PARA, CERT_CHAIN_POLICY_STATUS, CERT_CONTEXT, CERT_KEY_PROV_INFO_PROP_ID,
    CERT_NAME_SIMPLE_DISPLAY_TYPE, CERT_NCRYPT_KEY_SPEC, CERT_OPEN_STORE_FLAGS,
    CERT_SHA1_HASH_PROP_ID, CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
    CERT_STORE_READONLY_FLAG, CERT_SYSTEM_STORE_CURRENT_USER_ID, CERT_SYSTEM_STORE_LOCATION_SHIFT,
    CERT_TRUST_IS_NOT_TIME_VALID, CERT_TRUST_IS_REVOKED, CERT_TRUST_IS_UNTRUSTED_ROOT,
    CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG, CertCloseStore, CertCreateCertificateContext,
    CertEnumCertificatesInStore, CertFreeCertificateChain, CertFreeCertificateContext,
    CertGetCertificateChain, CertGetCertificateContextProperty, CertGetNameStringW, CertOpenStore,
    CertVerifyCertificateChainPolicy, CryptAcquireCertificatePrivateKey, NCRYPT_FLAGS,
    NCRYPT_HANDLE, NCRYPT_KEY_HANDLE, NCryptFreeObject, NCryptSignHash, PKCS_7_ASN_ENCODING,
    X509_ASN_ENCODING,
};
use windows::core::PCWSTR;

/// Trust-chain evaluation outcome returned by Windows CryptoAPI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CertTrustStatus {
    Trusted,
    UntrustedRoot,
    Expired,
    Revoked,
    Invalid,
    UnsupportedPlatform,
}

/// Result of evaluating a DER-encoded X.509 certificate against the Windows trust store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertChainReport {
    pub status: CertTrustStatus,
    pub error_status: u32,
    pub policy_error: u32,
    pub detail: String,
}

/// Read-only summary of a certificate in the Windows CurrentUser `MY` store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCertDetail {
    pub subject: String,
    pub issuer: String,
    pub thumbprint_hex: String,
    pub has_private_key: bool,
    pub not_before_unix: i64,
    pub not_after_unix: i64,
    pub expired: bool,
}

/// A digest signed by a non-exportable CNG key held by the Windows certificate store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsSignedDigest {
    pub signature: Vec<u8>,
    pub certificate_der: Vec<u8>,
    pub algorithm_name: String,
    pub algorithm_oid: String,
}

/// Sign a SHA-256 digest using the matching certificate in CurrentUser `MY`.
/// The private key is used in place and is never exported.
pub fn sign_digest_with_windows_cert(
    thumbprint_hex: &str,
    sha256_digest: &[u8],
) -> Result<WindowsSignedDigest> {
    crate::validate_windows_signing_input(thumbprint_hex, sha256_digest)?;
    let wanted: String = thumbprint_hex
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':')
        .flat_map(char::to_uppercase)
        .collect();
    if wanted.is_empty() || !wanted.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "certificate thumbprint must be hexadecimal",
        )));
    }
    let store_name: Vec<u16> = "MY\0".encode_utf16().collect();
    let flags = CERT_OPEN_STORE_FLAGS(
        (CERT_SYSTEM_STORE_CURRENT_USER_ID << CERT_SYSTEM_STORE_LOCATION_SHIFT)
            | CERT_STORE_OPEN_EXISTING_FLAG.0
            | CERT_STORE_READONLY_FLAG.0,
    );
    let store = unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            None,
            flags,
            Some(store_name.as_ptr().cast()),
        )
    }
    .map_err(|e| {
        PlatformError::Io(std::io::Error::other(format!(
            "CertOpenStore(CurrentUser\\MY) failed: {e}"
        )))
    })?;
    let mut prev: *const CERT_CONTEXT = std::ptr::null();
    let mut found = std::ptr::null();
    loop {
        let ctx = unsafe { CertEnumCertificatesInStore(store, Some(prev)) };
        if ctx.is_null() {
            break;
        }
        prev = ctx;
        if unsafe { read_thumbprint_hex(ctx) }.eq_ignore_ascii_case(&wanted) {
            found = ctx;
            break;
        }
    }
    if found.is_null() {
        let _ = unsafe { CertCloseStore(store, 0) };
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "certificate thumbprint was not found in CurrentUser\\MY",
        )));
    }
    let cert = unsafe { &*found };
    let cert_der =
        unsafe { std::slice::from_raw_parts(cert.pbCertEncoded, cert.cbCertEncoded as usize) }
            .to_vec();
    let mut key =
        windows::Win32::Security::Cryptography::HCRYPTPROV_OR_NCRYPT_KEY_HANDLE::default();
    let mut key_spec = windows::Win32::Security::Cryptography::CERT_KEY_SPEC(0);
    let mut caller_free = windows::Win32::Foundation::BOOL(0);
    let acquired = unsafe {
        CryptAcquireCertificatePrivateKey(
            found,
            CRYPT_ACQUIRE_ONLY_NCRYPT_KEY_FLAG,
            None,
            &mut key,
            Some(&mut key_spec),
            Some(&mut caller_free),
        )
    };
    if acquired.is_err() {
        let _ = unsafe { CertFreeCertificateContext(Some(found)) };
        let _ = unsafe { CertCloseStore(store, 0) };
        return Err(PlatformError::Io(std::io::Error::other(
            "certificate private key is unavailable or is not a CNG key",
        )));
    }
    if key_spec != CERT_NCRYPT_KEY_SPEC {
        if caller_free.as_bool() {
            let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(key.0)) };
        }
        let _ = unsafe { CertFreeCertificateContext(Some(found)) };
        let _ = unsafe { CertCloseStore(store, 0) };
        return Err(PlatformError::Io(std::io::Error::other(
            "certificate uses a non-CNG private key; only CNG keys are supported",
        )));
    }
    let alg_name: Vec<u16> = "SHA256\0".encode_utf16().collect();
    let padding = BCRYPT_PKCS1_PADDING_INFO {
        pszAlgId: PCWSTR(alg_name.as_ptr()),
    };
    let mut sig_len = 0u32;
    let sign_flags = NCRYPT_FLAGS(BCRYPT_PAD_PKCS1.0);
    let ncrypt_key = NCRYPT_KEY_HANDLE(key.0);
    let first = unsafe {
        NCryptSignHash(
            ncrypt_key,
            Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
            sha256_digest,
            None,
            &mut sig_len,
            sign_flags,
        )
    };
    let result = if first.is_err() || sig_len == 0 {
        Err(PlatformError::Io(std::io::Error::other(
            "NCryptSignHash could not size the signature; key or algorithm unsupported",
        )))
    } else {
        let mut signature = vec![0u8; sig_len as usize];
        match unsafe {
            NCryptSignHash(
                ncrypt_key,
                Some((&padding as *const BCRYPT_PKCS1_PADDING_INFO).cast()),
                sha256_digest,
                Some(&mut signature),
                &mut sig_len,
                sign_flags,
            )
        } {
            Ok(()) => {
                signature.truncate(sig_len as usize);
                Ok(WindowsSignedDigest {
                    signature,
                    certificate_der: cert_der,
                    algorithm_name: "SHA256withRSA".into(),
                    algorithm_oid: "1.2.840.113549.1.1.11".into(),
                })
            }
            Err(e) => Err(PlatformError::Io(std::io::Error::other(format!(
                "NCryptSignHash failed (key or algorithm unsupported): {e}"
            )))),
        }
    };
    if caller_free.as_bool() {
        let _ = unsafe { NCryptFreeObject(NCRYPT_HANDLE(key.0)) };
    }
    let _ = unsafe { CertFreeCertificateContext(Some(found)) };
    let _ = unsafe { CertCloseStore(store, 0) };
    result
}

fn filetime_to_unix(ft: FILETIME) -> i64 {
    let ticks = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    const WINDOWS_TO_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;
    (ticks as i64).saturating_sub(WINDOWS_TO_UNIX_EPOCH_100NS) / 10_000_000
}

fn current_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

unsafe fn read_name(ctx: *const CERT_CONTEXT, flags: u32) -> String {
    let needed =
        unsafe { CertGetNameStringW(ctx, CERT_NAME_SIMPLE_DISPLAY_TYPE, flags, None, None) };
    if needed <= 1 {
        return String::new();
    }
    let mut buf = vec![0u16; needed as usize];
    let written = unsafe {
        CertGetNameStringW(
            ctx,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            flags,
            None,
            Some(&mut buf),
        )
    };
    if written <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(written as usize - 1)])
}

unsafe fn read_thumbprint_hex(ctx: *const CERT_CONTEXT) -> String {
    let mut size = 0u32;
    let ok =
        unsafe { CertGetCertificateContextProperty(ctx, CERT_SHA1_HASH_PROP_ID, None, &mut size) };
    if ok.is_err() || size == 0 {
        return String::new();
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe {
        CertGetCertificateContextProperty(
            ctx,
            CERT_SHA1_HASH_PROP_ID,
            Some(buf.as_mut_ptr().cast()),
            &mut size,
        )
    }
    .is_err()
    {
        return String::new();
    }
    buf.truncate(size as usize);
    let mut out = String::with_capacity(buf.len() * 2);
    for b in buf {
        out.push_str(&format!("{b:02X}"));
    }
    out
}

unsafe fn has_private_key_prop(ctx: *const CERT_CONTEXT) -> bool {
    let mut size = 0u32;
    unsafe {
        CertGetCertificateContextProperty(ctx, CERT_KEY_PROV_INFO_PROP_ID, None, &mut size).is_ok()
    }
}

/// Evaluate a DER-encoded X.509 certificate's trust chain using the Windows certificate store.
pub fn verify_cert_chain_windows(cert_der: &[u8]) -> Result<CertChainReport> {
    if cert_der.is_empty() {
        return Ok(CertChainReport {
            status: CertTrustStatus::Invalid,
            error_status: 0,
            policy_error: 0,
            detail: "Empty certificate DER bytes".into(),
        });
    }
    let encoding = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;
    let ctx = unsafe { CertCreateCertificateContext(encoding, cert_der) };
    if ctx.is_null() {
        let code = unsafe { GetLastError().0 };
        return Ok(CertChainReport {
            status: CertTrustStatus::Invalid,
            error_status: code,
            policy_error: 0,
            detail: format!("CertCreateCertificateContext rejected DER (Win32 error {code})"),
        });
    }

    let para = CERT_CHAIN_PARA {
        cbSize: std::mem::size_of::<CERT_CHAIN_PARA>() as u32,
        ..Default::default()
    };
    let mut chain_ptr = std::ptr::null_mut();
    let chain_res =
        unsafe { CertGetCertificateChain(None, ctx, None, None, &para, 0, None, &mut chain_ptr) };
    if chain_res.is_err() || chain_ptr.is_null() {
        let code = unsafe { GetLastError().0 };
        let _ = unsafe { CertFreeCertificateContext(Some(ctx)) };
        return Err(PlatformError::Io(std::io::Error::other(format!(
            "CertGetCertificateChain failed (Win32 error {code})"
        ))));
    }

    let error_status = unsafe { (*chain_ptr).TrustStatus.dwErrorStatus };
    let policy_para = CERT_CHAIN_POLICY_PARA {
        cbSize: std::mem::size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
        dwFlags: windows::Win32::Security::Cryptography::CERT_CHAIN_POLICY_FLAGS(0),
        ..Default::default()
    };
    let mut policy_status = CERT_CHAIN_POLICY_STATUS {
        cbSize: std::mem::size_of::<CERT_CHAIN_POLICY_STATUS>() as u32,
        ..Default::default()
    };
    let policy_ok = unsafe {
        CertVerifyCertificateChainPolicy(
            CERT_CHAIN_POLICY_BASE,
            chain_ptr,
            &policy_para,
            &mut policy_status,
        )
    };

    let policy_error = if policy_ok.as_bool() {
        policy_status.dwError
    } else {
        unsafe { GetLastError().0 }
    };

    unsafe {
        CertFreeCertificateChain(chain_ptr);
        let _ = CertFreeCertificateContext(Some(ctx));
    }

    let (status, detail) = if (error_status & CERT_TRUST_IS_REVOKED) != 0 {
        (
            CertTrustStatus::Revoked,
            "Certificate is marked revoked by Windows trust chain".into(),
        )
    } else if (error_status & CERT_TRUST_IS_NOT_TIME_VALID) != 0 {
        (
            CertTrustStatus::Expired,
            "Certificate or chain element is expired or not yet valid".into(),
        )
    } else if (error_status & CERT_TRUST_IS_UNTRUSTED_ROOT) != 0 {
        (
            CertTrustStatus::UntrustedRoot,
            "Certificate chains to a root not trusted by Windows".into(),
        )
    } else if error_status == 0 && policy_error == 0 {
        (
            CertTrustStatus::Trusted,
            "Trusted by Windows base certificate chain policy".into(),
        )
    } else {
        (
            CertTrustStatus::Invalid,
            format!(
                "Windows trust chain error_status=0x{error_status:08X} policy_error=0x{policy_error:08X}"
            ),
        )
    };

    Ok(CertChainReport {
        status,
        error_status,
        policy_error,
        detail,
    })
}

/// Enumerate certificates in the CurrentUser `MY` store without exporting private keys.
pub fn list_windows_store_cert_details() -> Result<Vec<StoreCertDetail>> {
    let store_name: Vec<u16> = "MY\0".encode_utf16().collect();
    let flags = CERT_OPEN_STORE_FLAGS(
        (CERT_SYSTEM_STORE_CURRENT_USER_ID << CERT_SYSTEM_STORE_LOCATION_SHIFT)
            | CERT_STORE_OPEN_EXISTING_FLAG.0
            | CERT_STORE_READONLY_FLAG.0,
    );
    let store = unsafe {
        CertOpenStore(
            CERT_STORE_PROV_SYSTEM_W,
            X509_ASN_ENCODING | PKCS_7_ASN_ENCODING,
            None,
            flags,
            Some(store_name.as_ptr().cast()),
        )
    }
    .map_err(|e| {
        PlatformError::Io(std::io::Error::other(format!(
            "CertOpenStore(CurrentUser\\MY) failed: {e}"
        )))
    })?;

    let now = current_unix_secs();
    let mut out = Vec::new();
    let mut prev: *const CERT_CONTEXT = std::ptr::null();
    loop {
        let ctx = unsafe { CertEnumCertificatesInStore(store, Some(prev)) };
        if ctx.is_null() {
            break;
        }
        prev = ctx;
        let info = unsafe { (*ctx).pCertInfo };
        let (not_before_unix, not_after_unix) = if !info.is_null() {
            unsafe {
                (
                    filetime_to_unix((*info).NotBefore),
                    filetime_to_unix((*info).NotAfter),
                )
            }
        } else {
            (0, 0)
        };
        let expired = not_after_unix > 0 && now > not_after_unix;
        let subject = unsafe { read_name(ctx, 0) };
        let issuer = unsafe { read_name(ctx, 1) };
        let thumbprint_hex = unsafe { read_thumbprint_hex(ctx) };
        let has_private_key = unsafe { has_private_key_prop(ctx) };
        out.push(StoreCertDetail {
            subject,
            issuer,
            thumbprint_hex,
            has_private_key,
            not_before_unix,
            not_after_unix,
            expired,
        });
    }
    let _ = unsafe { CertCloseStore(store, 0) };
    let _ = PCWSTR::null();
    Ok(out)
}
