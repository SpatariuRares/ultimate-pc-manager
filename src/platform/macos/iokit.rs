//! macOS: a small reader of the I/O Kit registry. It walks services of a
//! class and copies their properties into plain Rust [`Value`]s, so the
//! readers built on it (disks today) convert captured dictionaries in tests
//! without touching I/O Kit.
//!
//! The framework calls are declared here directly (I/O Kit and Core
//! Foundation are system frameworks every Mac has), so no binding crate is
//! needed.

use std::collections::BTreeMap;
use std::ffi::{c_char, c_void, CStr, CString};

/// A property value of the registry: the kinds the readers use. Anything
/// else (data, dates, arrays) is [`Value::Other`].
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(i64),
    Text(String),
    Bool(bool),
    Dict(Dict),
    Other,
}

/// A registry dictionary, by key.
pub type Dict = BTreeMap<String, Value>;

/// The number `key` of `dict`, when it is one.
pub fn number(dict: &Dict, key: &str) -> Option<i64> {
    match dict.get(key) {
        Some(Value::Number(n)) => Some(*n),
        _ => None,
    }
}

/// The text `key` of `dict`, when it is one.
pub fn text<'a>(dict: &'a Dict, key: &str) -> Option<&'a str> {
    match dict.get(key) {
        Some(Value::Text(t)) => Some(t),
        _ => None,
    }
}

/// The dictionary `key` of `dict`, when it is one.
pub fn dict<'a>(dict: &'a Dict, key: &str) -> Option<&'a Dict> {
    match dict.get(key) {
        Some(Value::Dict(d)) => Some(d),
        _ => None,
    }
}

type IoObject = u32;
type CfRef = *const c_void;
type CfIndex = isize;
type CfTypeId = usize;

const KERN_SUCCESS: i32 = 0;
/// `kIOMainPortDefault`: the default main port is the null port.
const MAIN_PORT_DEFAULT: u32 = 0;
const SERVICE_PLANE: &CStr = c"IOService";
const UTF8: u32 = 0x0800_0100;
const SINT64: CfIndex = 4;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CfRef;
    fn IOServiceGetMatchingServices(main_port: u32, matching: CfRef, existing: *mut IoObject) -> i32;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> i32;
    fn IORegistryEntryCreateCFProperties(entry: IoObject, properties: *mut CfRef, allocator: CfRef, options: u32) -> i32;
    fn IORegistryEntryGetParentEntry(entry: IoObject, plane: *const c_char, parent: *mut IoObject) -> i32;
    fn IORegistryEntryGetChildIterator(entry: IoObject, plane: *const c_char, iterator: *mut IoObject) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CfRef);
    fn CFGetTypeID(cf: CfRef) -> CfTypeId;
    fn CFDictionaryGetTypeID() -> CfTypeId;
    fn CFStringGetTypeID() -> CfTypeId;
    fn CFNumberGetTypeID() -> CfTypeId;
    fn CFBooleanGetTypeID() -> CfTypeId;
    fn CFDictionaryGetCount(dict: CfRef) -> CfIndex;
    fn CFDictionaryGetKeysAndValues(dict: CfRef, keys: *mut CfRef, values: *mut CfRef);
    fn CFStringGetLength(s: CfRef) -> CfIndex;
    fn CFStringGetMaximumSizeForEncoding(length: CfIndex, encoding: u32) -> CfIndex;
    fn CFStringGetCString(s: CfRef, buffer: *mut c_char, size: CfIndex, encoding: u32) -> u8;
    fn CFNumberGetValue(n: CfRef, kind: CfIndex, out: *mut c_void) -> u8;
    fn CFBooleanGetValue(b: CfRef) -> u8;
}

/// One registry entry, released when dropped.
pub struct Entry(IoObject);

impl Drop for Entry {
    fn drop(&mut self) {
        unsafe { IOObjectRelease(self.0) };
    }
}

impl Entry {
    /// The entry's properties; `None` when they cannot be read.
    pub fn properties(&self) -> Option<Dict> {
        let mut props: CfRef = std::ptr::null();
        let status = unsafe { IORegistryEntryCreateCFProperties(self.0, &mut props, std::ptr::null(), 0) };
        if status != KERN_SUCCESS || props.is_null() {
            return None;
        }
        let value = unsafe { convert(props) };
        unsafe { CFRelease(props) };
        match value {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }

    /// The entry's provider in the service plane.
    pub fn parent(&self) -> Option<Entry> {
        let mut parent: IoObject = 0;
        let status = unsafe { IORegistryEntryGetParentEntry(self.0, SERVICE_PLANE.as_ptr(), &mut parent) };
        (status == KERN_SUCCESS && parent != 0).then_some(Entry(parent))
    }

    /// The entries it provides for in the service plane.
    pub fn children(&self) -> Vec<Entry> {
        let mut iterator: IoObject = 0;
        let status = unsafe { IORegistryEntryGetChildIterator(self.0, SERVICE_PLANE.as_ptr(), &mut iterator) };
        if status != KERN_SUCCESS {
            return Vec::new();
        }
        drain(iterator)
    }
}

/// Every service of class `class` (and its subclasses) registered now.
pub fn services(class: &str) -> Vec<Entry> {
    let Ok(name) = CString::new(class) else { return Vec::new() };
    let matching = unsafe { IOServiceMatching(name.as_ptr()) };
    if matching.is_null() {
        return Vec::new();
    }
    let mut iterator: IoObject = 0;
    // The call takes the matching dictionary's reference, whatever it returns.
    let status = unsafe { IOServiceGetMatchingServices(MAIN_PORT_DEFAULT, matching, &mut iterator) };
    if status != KERN_SUCCESS {
        return Vec::new();
    }
    drain(iterator)
}

/// The power sources I/O Kit lists (`IOPSCopyPowerSourcesInfo`): the
/// type of the one providing power now ("AC Power", "Battery Power",
/// "UPS Power") and each source's description (keys of `IOPSKeys.h`). A
/// Mac without battery or UPS lists no source.
pub fn power_sources() -> (Option<String>, Vec<Dict>) {
    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> CfRef;
        fn IOPSCopyPowerSourcesList(blob: CfRef) -> CfRef;
        fn IOPSGetPowerSourceDescription(blob: CfRef, source: CfRef) -> CfRef;
        fn IOPSGetProvidingPowerSourceType(blob: CfRef) -> CfRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(array: CfRef) -> CfIndex;
        fn CFArrayGetValueAtIndex(array: CfRef, index: CfIndex) -> CfRef;
    }
    // SAFETY: the info and the list follow the Create rule and are released
    // once; the providing type and each description follow the Get rule
    // (borrowed, converted before the info is released); nulls are skipped.
    unsafe {
        let info = IOPSCopyPowerSourcesInfo();
        if info.is_null() {
            return (None, Vec::new());
        }
        let providing = IOPSGetProvidingPowerSourceType(info);
        let providing = match (!providing.is_null()).then(|| convert(providing)) {
            Some(Value::Text(t)) => Some(t),
            _ => None,
        };
        let mut sources = Vec::new();
        let list = IOPSCopyPowerSourcesList(info);
        if !list.is_null() {
            for i in 0..CFArrayGetCount(list) {
                let description = IOPSGetPowerSourceDescription(info, CFArrayGetValueAtIndex(list, i));
                if let Some(Value::Dict(d)) = (!description.is_null()).then(|| convert(description)) {
                    sources.push(d);
                }
            }
            CFRelease(list);
        }
        CFRelease(info);
        (providing, sources)
    }
}

/// The entries of `iterator`, which is released.
fn drain(iterator: IoObject) -> Vec<Entry> {
    let mut entries = Vec::new();
    loop {
        let next = unsafe { IOIteratorNext(iterator) };
        if next == 0 {
            break;
        }
        entries.push(Entry(next));
    }
    unsafe { IOObjectRelease(iterator) };
    entries
}

/// A Core Foundation value as a [`Value`]; `cf` is borrowed.
pub(crate) unsafe fn convert(cf: CfRef) -> Value {
    let kind = unsafe { CFGetTypeID(cf) };
    if kind == unsafe { CFDictionaryGetTypeID() } {
        let count = unsafe { CFDictionaryGetCount(cf) }.max(0) as usize;
        let mut keys = vec![std::ptr::null(); count];
        let mut values = vec![std::ptr::null(); count];
        unsafe { CFDictionaryGetKeysAndValues(cf, keys.as_mut_ptr(), values.as_mut_ptr()) };
        let mut dict = Dict::new();
        for (k, v) in keys.into_iter().zip(values) {
            if let Value::Text(key) = unsafe { convert(k) } {
                dict.insert(key, unsafe { convert(v) });
            }
        }
        Value::Dict(dict)
    } else if kind == unsafe { CFStringGetTypeID() } {
        let size = unsafe { CFStringGetMaximumSizeForEncoding(CFStringGetLength(cf), UTF8) } + 1;
        let mut buffer = vec![0 as c_char; size.max(1) as usize];
        if unsafe { CFStringGetCString(cf, buffer.as_mut_ptr(), size, UTF8) } == 0 {
            return Value::Other;
        }
        Value::Text(unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy().into_owned())
    } else if kind == unsafe { CFNumberGetTypeID() } {
        let mut n: i64 = 0;
        // A number that does not fit (a large unsigned tally) is still converted, wrapped; the readers check signs.
        unsafe { CFNumberGetValue(cf, SINT64, (&mut n as *mut i64).cast()) };
        Value::Number(n)
    } else if kind == unsafe { CFBooleanGetTypeID() } {
        Value::Bool(unsafe { CFBooleanGetValue(cf) } != 0)
    } else {
        Value::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_mac_the_registry_has_block_storage_drivers_with_statistics() {
        let drivers = services("IOBlockStorageDriver");
        assert!(!drivers.is_empty(), "a Mac has at least one disk");
        let props = drivers[0].properties().expect("the driver's properties");
        let stats = dict(&props, "Statistics").expect("a Statistics dictionary");
        assert!(number(stats, "Bytes (Read)").is_some_and(|b| b > 0), "{stats:?}");
    }
}
