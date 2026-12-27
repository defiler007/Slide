// Copyright (C) 2026 Slide contributors
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Embedded Authenticode signatures for Properties. Windows supplies both the trust
//! decision and the certificate from that same verification, never a version resource.

use std::mem::size_of;
use std::path::Path;
use std::time::SystemTime;

use windows::Win32::Foundation::{FILETIME, HWND, TRUST_E_BAD_DIGEST, TRUST_E_NOSIGNATURE};
use windows::Win32::Security::Cryptography::{
    CERT_CONTEXT, CERT_NAME_ISSUER_FLAG, CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW,
};
use windows::Win32::Security::WinTrust::{
    WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
    WINTRUST_SIGNATURE_SETTINGS, WSS_GET_SECONDARY_SIG_COUNT, WSS_VERIFY_SPECIFIC,
    WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE,
    WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvCertFromChain,
    WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData, WinVerifyTrust,
};
use windows::core::{PCSTR, PCWSTR};

/// Result of the local Windows trust policy, without online revocation checks.
#[derive(Debug, PartialEq, Eq)]
pub enum Trust {
    /// Windows accepted this signature.
    Verified,
    /// The file digest did not match.
    DigestMismatch,
    /// A signature is present, but Windows did not accept it.
    Failed,
}

/// One embedded signature, with optional certificate and timestamp information.
#[derive(Debug)]
pub struct Signature {
    /// Windows policy result for this signature alone.
    pub trust: Trust,
    /// Subject of the signing certificate, not the file's author field.
    pub signer: Option<String>,
    /// Authority that issued the signing certificate.
    pub issuer: Option<String>,
    /// Signer digest algorithm name, or its OID if unknown.
    pub digest: Option<String>,
    /// Verification time when backed by a successful countersignature.
    pub timestamp: Option<SystemTime>,
    /// Start of the signing certificate's validity interval.
    pub valid_from: Option<SystemTime>,
    /// End of the signing certificate's validity interval.
    pub valid_until: Option<SystemTime>,
}

/// Read on a background thread: verification can involve hashing the entire file.
pub fn read(path: &Path) -> Vec<Signature> {
    let Ok(path) = std::path::absolute(path) else {
        return Vec::new();
    };
    let name = arke_core::wide(path.as_os_str());
    if name[..name.len() - 1].contains(&0) {
        return Vec::new();
    }
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    let (primary, count) = verify(&mut file, 0);
    // Bound both repeated hashing and the number of rows a file can add to the window.
    primary
        .into_iter()
        .chain((1..=count.min(15)).filter_map(|i| verify(&mut file, i).0))
        .collect()
}

fn verify(file: &mut WINTRUST_FILE_INFO, index: u32) -> (Option<Signature>, u32) {
    let mut settings = WINTRUST_SIGNATURE_SETTINGS {
        cbStruct: size_of::<WINTRUST_SIGNATURE_SETTINGS>() as u32,
        dwIndex: index,
        dwFlags: if index == 0 {
            WSS_VERIFY_SPECIFIC | WSS_GET_SECONDARY_SIG_COUNT
        } else {
            WSS_VERIFY_SPECIFIC
        },
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        pSignatureSettings: &raw mut settings,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let silent = HWND((-1isize) as *mut _);
    // SAFETY: file, its terminated path, settings and data stay alive for both calls.
    // WTD_CHOICE_FILE matches pFile. Always close the provider, even on trust failure.
    let result = unsafe { WinVerifyTrust(silent, &raw mut action, (&raw mut data).cast()) };
    let mut signature = if result == TRUST_E_NOSIGNATURE.0 || data.hWVTStateData.is_invalid() {
        None
    } else {
        // SAFETY: the returned state remains open until the close call below.
        unsafe { signer(&data, result) }
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: the original action, file, signature settings and state are still live.
    unsafe { WinVerifyTrust(silent, &raw mut action, (&raw mut data).cast()) };
    // A digest mismatch can stop verification before Windows builds a signer
    // chain. Keep the integrity failure even when no certificate is available.
    if result == TRUST_E_BAD_DIGEST.0 && signature.is_none() {
        signature = Some(Signature {
            trust: Trust::DigestMismatch,
            signer: None,
            issuer: None,
            digest: None,
            timestamp: None,
            valid_from: None,
            valid_until: None,
        });
    }
    (signature, settings.cSecondarySigs)
}

/// # Safety
/// `data` must own a live WinVerifyTrust state for the requested signature.
unsafe fn signer(data: &WINTRUST_DATA, result: i32) -> Option<Signature> {
    // Failed checks can leave partial chains. Copy only owned strings and dates before CLOSE.
    // SAFETY: the caller keeps the trust provider state open.
    let provider = unsafe { WTHelperProvDataFromStateData(data.hWVTStateData) };
    if provider.is_null() {
        return None;
    }
    // SAFETY: the provider is live; the helper returns null for an absent first signer.
    let chain = unsafe { WTHelperGetProvSignerFromChain(provider, 0, false, 0) };
    // SAFETY: a non-null chain is borrowed from the open provider.
    let signer = unsafe { chain.as_ref() }?;
    // SAFETY: the signer owns its optional message information until CLOSE.
    let info = unsafe { signer.psSigner.as_ref() }?;
    // SAFETY: chain was checked above; missing certificates return null.
    let entry = unsafe { WTHelperGetProvCertFromChain(chain, 0) };
    // SAFETY: a non-null entry is part of the live chain.
    let entry = unsafe { entry.as_ref() };
    // SAFETY: a non-null context is borrowed from that certificate entry.
    let cert = entry.and_then(|c| unsafe { c.pCert.as_ref() });
    // SAFETY: the certificate context owns its optional information.
    let validity = cert.and_then(|c| unsafe { c.pCertInfo.as_ref() });
    let oid = info.HashAlgorithm.pszObjId;
    let digest = if oid.is_null() {
        None
    } else {
        // SAFETY: the non-null algorithm identifier is a provider-owned C string.
        unsafe { PCSTR(oid.0).to_string() }
            .ok()
            .map(|id| match id.as_str() {
                "1.3.14.3.2.26" => "SHA-1".into(),
                "2.16.840.1.101.3.4.2.1" => "SHA-256".into(),
                "2.16.840.1.101.3.4.2.2" => "SHA-384".into(),
                "2.16.840.1.101.3.4.2.3" => "SHA-512".into(),
                _ => id,
            })
    };
    // Without a countersignature sftVerifyAsOf may simply be the current time.
    let counter = if signer.csCounterSigners > 0 {
        // SAFETY: the signer reports at least one entry in its counter-signer array.
        unsafe { signer.pasCounterSigners.as_ref() }
    } else {
        None
    };
    let timestamp = counter
        .filter(|c| c.dwError == 0)
        .and_then(|_| date(signer.sftVerifyAsOf));
    Some(Signature {
        trust: if result == 0 {
            Trust::Verified
        } else if result == TRUST_E_BAD_DIGEST.0 {
            Trust::DigestMismatch
        } else {
            Trust::Failed
        },
        // SAFETY: the provider keeps the certificate live during subject lookup.
        signer: cert.and_then(|c| unsafe { name(c, 0) }),
        // SAFETY: the same certificate remains live during issuer lookup.
        issuer: cert.and_then(|c| unsafe { name(c, CERT_NAME_ISSUER_FLAG) }),
        digest,
        timestamp,
        valid_from: validity.and_then(|c| date(c.NotBefore)),
        valid_until: validity.and_then(|c| date(c.NotAfter)),
    })
}

fn date(time: FILETIME) -> Option<SystemTime> {
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    if ticks == 0 {
        return None;
    }
    arke_core::time::system_time_from_filetime(ticks)
}

/// # Safety
/// The certificate context and its contents must remain valid for the call.
unsafe fn name(cert: &CERT_CONTEXT, flags: u32) -> Option<String> {
    let mut buffer = [0u16; 1024];
    // SAFETY: the provider still owns this certificate. Windows receives the slice's
    // capacity and returns the count including the terminating NUL.
    let len = unsafe {
        CertGetNameStringW(
            cert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            flags,
            None,
            Some(&mut buffer),
        )
    } as usize;
    (len > 1 && len <= buffer.len()).then(|| String::from_utf16_lossy(&buffer[..len - 1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_unsigned_files_have_no_signer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unsigned.exe");
        assert!(read(&path).is_empty());
        std::fs::write(&path, b"not signed").unwrap();
        assert!(read(&path).is_empty());
    }

    #[test]
    fn reads_an_embedded_windows_signer_without_requiring_online_trust() {
        let system = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("System32");
        let signature = ["ntoskrnl.exe", "ntdll.dll", "wintrust.dll", "winload.efi"]
            .iter()
            .find_map(|file| read(&system.join(file)).into_iter().next())
            .expect("embedded signature on a Windows system component");
        assert!(signature.signer.is_some());
        assert!(signature.issuer.is_some());
        assert!(signature.digest.is_some());
        assert!(signature.valid_from.unwrap() < signature.valid_until.unwrap());
    }
}
