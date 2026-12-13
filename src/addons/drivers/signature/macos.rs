//! macOS: an extension's signer, from the Security framework's static-code
//! check of its bundle (the app-wide check the Processes page also uses).
//! There is no WHQL on a Mac.

use super::Signature;
use crate::signature::CodeSignature;

/// The signature of the extension bundle at `path`, with normal rights.
pub fn check(path: &str) -> Signature {
    of(crate::signature::code_signature(path))
}

/// The driver list's verdict for what the static-code check found: ad-hoc
/// code has no signer, so it counts as unsigned; a signature that does not
/// verify is never shown as signed.
pub fn of(found: CodeSignature) -> Signature {
    match found {
        CodeSignature::Signed { publisher, .. } => Signature::Signed { signer: publisher },
        CodeSignature::AdHoc | CodeSignature::Unsigned => Signature::Unsigned,
        CodeSignature::Invalid(why) => Signature::CouldNotCheck(crate::i18n::tf("drivers.signature.doesNotVerify", &[("why", &why)])),
        CodeSignature::CouldNotCheck(why) => Signature::CouldNotCheck(why),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_static_code_check_becomes_the_signature_column() {
        let signed = CodeSignature::Signed { publisher: "Apple".into(), team: None, apple: true };
        assert_eq!(of(signed), Signature::Signed { signer: "Apple".into() });
        let team = CodeSignature::Signed { publisher: "NordVPN S.A.".into(), team: Some("W5W395V82Y".into()), apple: false };
        assert_eq!(of(team).signer(), Some("NordVPN S.A."));
        assert_eq!(of(CodeSignature::AdHoc), Signature::Unsigned);
        assert_eq!(of(CodeSignature::Unsigned), Signature::Unsigned);
        assert!(matches!(of(CodeSignature::Invalid("modified".into())), Signature::CouldNotCheck(w) if w.contains("does not verify")));
    }

    #[test]
    fn real_mac_an_apple_bundle_is_signed_by_apple() {
        assert_eq!(check("/System/Applications/Calculator.app"), Signature::Signed { signer: "Apple".into() });
    }
}
