//! AMD's add-on (the Ryzen Master Monitoring SDK) as the rest of the app
//! names it: its source, where to get it, and the reasons its rows give
//! when it is missing. Power & Freq's band reads these words on every
//! system; only the Windows provider ([`super::ryzen`]) ever reports them.

/// The provider's name in "Sources on this PC" / "Read from".
pub const SOURCE: &str = "AMD Ryzen Master SDK";
/// Where AMD offers the SDK ("Get AMD's add-on").
pub const AMD_URL: &str = "https://www.amd.com/en/developer/ryzen-master-monitoring-sdk.html";
/// The SDK is not installed.
pub const NEEDS_SDK: &str = "needs AMD's add-on";
/// The SDK is installed, but older than the interface this app calls.
pub const SDK_TOO_OLD: &str = "AMD's add-on is too old; install the latest";
/// The SDK is installed but this app runs without administrator rights.
pub const NEEDS_ADMIN: &str = "needs administrator";
