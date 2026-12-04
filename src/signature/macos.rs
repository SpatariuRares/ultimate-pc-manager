//! macOS: who signed a program, from the Security framework's static-code
//! check. Apple's own code ("anchor apple") is published by Apple; other
//! code by the name in its leaf certificate (the developer or company of a
//! Developer ID), else its team identifier. Ad-hoc signed and unsigned code
//! has no publisher.
//!
//! [`code_signature`] is the one reader: the Processes page's Publisher
//! column, the driver list and the installed apps call it, and it checks
//! each executable once (a process-wide cache), since a check reads and
//! hashes the file.
//!
//! The rule that names the publisher ([`publisher_of`]) is pure and tested
//! on literals; the check itself on real system programs (`real_mac_`).

use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::sync::{LazyLock, Mutex};

use crate::signature::Signature;
use crate::availability::SystemFacility;

/// The system facilities this reader implements here: the publisher of the
/// static-code check; no program carries the Microsoft Windows signature.
pub const FACILITIES: &[SystemFacility] = &[SystemFacility::FileSignatures];

/// What the static-code check found for one program file or bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CodeSignature {
    /// A valid signature with a signer identity.
    Signed {
        /// Who the Publisher column names: "Apple", the developer's name,
        /// or the team identifier.
        publisher: String,
        /// The team identifier of the signing certificate, when it has one.
        team: Option<String>,
        /// Apple's own code (it satisfies the "anchor apple" requirement).
        apple: bool,
    },
    /// Signed without an identity (ad hoc, as the linker signs local builds).
    AdHoc,
    /// No signature at all.
    Unsigned,
    /// A signature that does not verify (a modified file); says why.
    Invalid(String),
    /// The check itself failed (no such file, unreadable); says why.
    CouldNotCheck(String),
}

/// The publisher of signed code: "Apple" for Apple's own code, else the
/// name of the leaf certificate's subject without its kind
/// ("Developer ID Application: ") and its team suffix (" (TEAMID)"), else
/// the team identifier. None when there is nothing to name.
pub fn publisher_of(leaf_subject: Option<&str>, team: Option<&str>, apple: bool) -> Option<String> {
    if apple {
        return Some("Apple".into());
    }
    const KINDS: [&str; 5] = ["Developer ID Application: ", "Apple Distribution: ", "Apple Development: ", "Mac Developer: ", "3rd Party Mac Developer Application: "];
    let named = leaf_subject.and_then(|s| KINDS.iter().find_map(|k| s.strip_prefix(k))).map(|name| {
        let name = name.trim();
        match team {
            Some(t) => name.strip_suffix(&format!("({t})")).unwrap_or(name).trim_end().to_string(),
            None => name.to_string(),
        }
    });
    named.filter(|n| !n.is_empty()).or_else(|| team.filter(|t| !t.is_empty()).map(str::to_string))
}

/// The signature of the program file or bundle at `path`, checked once per
/// path for the whole app (resources are not re-hashed: the executable's
/// own signature and its identity are what is shown).
pub fn code_signature(path: &str) -> CodeSignature {
    static CHECKED: LazyLock<Mutex<HashMap<String, CodeSignature>>> = LazyLock::new(Mutex::default);
    if let Some(known) = crate::platform::lock_state(&CHECKED).get(path) {
        return known.clone();
    }
    let found = check(path);
    crate::platform::lock_state(&CHECKED).insert(path.to_string(), found.clone());
    found
}

/// The verified signature of the file at `path`: its publisher as the
/// signer. Never Microsoft's.
pub fn verify(path: &str) -> Option<Signature> {
    match code_signature(path) {
        CodeSignature::Signed { publisher, .. } => Some(Signature { signer: publisher, microsoft: false }),
        _ => None,
    }
}

// --- The Security framework -------------------------------------------------

type CfRef = *const c_void;
type OsStatus = i32;

/// `kSecCSSigningInformation`: include the certificates and team.
const SIGNING_INFORMATION: u32 = 1 << 1;
/// `kSecCSDoNotValidateResources`: check the executable, not every resource.
const DO_NOT_VALIDATE_RESOURCES: u32 = 1 << 2;
/// `errSecCSUnsigned`.
const UNSIGNED: OsStatus = -67062;
const UTF8: u32 = 0x0800_0100;

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecStaticCodeCreateWithPath(path: CfRef, flags: u32, code: *mut CfRef) -> OsStatus;
    fn SecStaticCodeCheckValidity(code: CfRef, flags: u32, requirement: CfRef) -> OsStatus;
    fn SecRequirementCreateWithString(text: CfRef, flags: u32, requirement: *mut CfRef) -> OsStatus;
    fn SecCodeCopySigningInformation(code: CfRef, flags: u32, information: *mut CfRef) -> OsStatus;
    fn SecCertificateCopySubjectSummary(certificate: CfRef) -> CfRef;
    static kSecCodeInfoCertificates: CfRef;
    static kSecCodeInfoTeamIdentifier: CfRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CfRef);
    fn CFURLCreateFromFileSystemRepresentation(allocator: CfRef, buffer: *const u8, length: isize, directory: u8) -> CfRef;
    fn CFStringCreateWithCString(allocator: CfRef, text: *const std::ffi::c_char, encoding: u32) -> CfRef;
    fn CFDictionaryGetValue(dict: CfRef, key: CfRef) -> CfRef;
    fn CFArrayGetCount(array: CfRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfRef, index: isize) -> CfRef;
}

/// An owned Core Foundation reference, released when dropped.
struct Owned(CfRef);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the reference came from a Create or Copy call and is released once.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// A borrowed Core Foundation string as text.
fn text_of(cf: CfRef) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    // SAFETY: `cf` is a live, borrowed CF object.
    match unsafe { crate::platform::macos::iokit::convert(cf) } {
        crate::platform::macos::iokit::Value::Text(t) => Some(t),
        _ => None,
    }
}

/// Whether `code` satisfies the requirement written as `text`.
fn satisfies(code: CfRef, text: &str) -> bool {
    let Ok(text) = CString::new(text) else { return false };
    // SAFETY: a NUL-terminated string; the result is owned.
    let text = Owned(unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) });
    let mut requirement = std::ptr::null();
    // SAFETY: `requirement` is an out-param, owned on success.
    if text.0.is_null() || unsafe { SecRequirementCreateWithString(text.0, 0, &mut requirement) } != 0 {
        return false;
    }
    let requirement = Owned(requirement);
    // SAFETY: both references are live.
    unsafe { SecStaticCodeCheckValidity(code, DO_NOT_VALIDATE_RESOURCES, requirement.0) == 0 }
}

/// The static-code check of `path`, uncached.
fn check(path: &str) -> CodeSignature {
    if path.is_empty() || path.contains('\0') {
        return CodeSignature::CouldNotCheck("no program file".into());
    }
    // SAFETY: the buffer is `path.len()` bytes; the URL is owned.
    let url = Owned(unsafe { CFURLCreateFromFileSystemRepresentation(std::ptr::null(), path.as_ptr(), path.len() as isize, 0) });
    if url.0.is_null() {
        return CodeSignature::CouldNotCheck("not a file path".into());
    }
    let mut code = std::ptr::null();
    // SAFETY: `code` is an out-param, owned on success.
    let status = unsafe { SecStaticCodeCreateWithPath(url.0, 0, &mut code) };
    if status != 0 {
        return CodeSignature::CouldNotCheck(format!("the file could not be opened (error {status})"));
    }
    let code = Owned(code);
    // SAFETY: `code` is live; no requirement.
    match unsafe { SecStaticCodeCheckValidity(code.0, DO_NOT_VALIDATE_RESOURCES, std::ptr::null()) } {
        0 => {}
        UNSIGNED => return CodeSignature::Unsigned,
        status => return CodeSignature::Invalid(format!("the signature does not verify (error {status})")),
    }
    let mut info = std::ptr::null();
    // SAFETY: `info` is an out-param, owned on success.
    if unsafe { SecCodeCopySigningInformation(code.0, SIGNING_INFORMATION, &mut info) } != 0 || info.is_null() {
        return CodeSignature::CouldNotCheck("its signing information could not be read".into());
    }
    let info = Owned(info);
    // SAFETY: the keys are framework constants; the values are borrowed from `info`.
    let (certificates, team) = unsafe { (CFDictionaryGetValue(info.0, kSecCodeInfoCertificates), text_of(CFDictionaryGetValue(info.0, kSecCodeInfoTeamIdentifier))) };
    // SAFETY: `certificates` is a borrowed CFArray when present.
    if certificates.is_null() || unsafe { CFArrayGetCount(certificates) } == 0 {
        return CodeSignature::AdHoc;
    }
    // SAFETY: index 0 (the leaf) is within the non-empty array; the summary is owned.
    let summary = Owned(unsafe { SecCertificateCopySubjectSummary(CFArrayGetValueAtIndex(certificates, 0)) });
    let apple = satisfies(code.0, "anchor apple");
    match publisher_of(text_of(summary.0).as_deref(), team.as_deref(), apple) {
        Some(publisher) => CodeSignature::Signed { publisher, team, apple },
        None => CodeSignature::AdHoc,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apple_code_is_published_by_apple() {
        assert_eq!(publisher_of(Some("Software Signing"), None, true).as_deref(), Some("Apple"));
    }

    #[test]
    fn a_developer_id_names_the_developer_without_its_team() {
        let subject = "Developer ID Application: Google LLC (EQHXZ8M8AV)";
        assert_eq!(publisher_of(Some(subject), Some("EQHXZ8M8AV"), false).as_deref(), Some("Google LLC"));
        assert_eq!(publisher_of(Some("Apple Development: Jane Doe (AB12CD34EF)"), Some("XYZ9876543"), false).as_deref(), Some("Jane Doe (AB12CD34EF)"), "a personal ID keeps its own code");
    }

    #[test]
    fn an_app_store_app_is_named_by_its_team() {
        assert_eq!(publisher_of(Some("Apple Mac OS Application Signing"), Some("57582W7PR6"), false).as_deref(), Some("57582W7PR6"));
        assert_eq!(publisher_of(Some("Some Other Certificate"), None, false), None);
    }

    #[test]
    fn real_mac_a_system_program_is_signed_by_apple() {
        assert_eq!(verify("/bin/ls"), Some(Signature { signer: "Apple".into(), microsoft: false }));
        assert!(matches!(code_signature("/System/Applications/Calculator.app"), CodeSignature::Signed { apple: true, .. }));
    }

    #[test]
    fn real_mac_the_tests_own_build_has_no_publisher_and_a_missing_file_could_not_be_checked() {
        let me = std::env::current_exe().expect("own path");
        let mine = code_signature(&me.to_string_lossy());
        assert!(matches!(mine, CodeSignature::AdHoc | CodeSignature::Unsigned), "{mine:?}");
        assert_eq!(verify(&me.to_string_lossy()), None);
        assert!(matches!(code_signature("/no/such/program"), CodeSignature::CouldNotCheck(_)));
    }
}
