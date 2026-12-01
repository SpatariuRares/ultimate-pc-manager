//! Property lists (macOS): the XML and the binary form, read into one
//! [`Value`] tree. The launchd job files are read with it (Services, and
//! the Startup page's launch agents and daemons).

/// One value of a property list. Dates and data are kept only as their kind.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Bool(bool),
    Integer(i64),
    Real(f64),
    Date,
    Data,
    Array(Vec<Value>),
    Dict(Vec<(String, Value)>),
}

impl Value {
    /// The value of `key` in a dictionary.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// The property list in `bytes` (XML or binary), or `None` when it is neither.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    if bytes.starts_with(b"bplist00") {
        return binary::parse(bytes);
    }
    xml::parse(std::str::from_utf8(bytes).ok()?)
}

/// The XML form: elements without attributes inside `<plist>`.
mod xml {
    use super::Value;

    /// One tag: its name, and whether it closes (`</x>`) or is empty (`<x/>`).
    struct Tag<'a> {
        name: &'a str,
        closing: bool,
        empty: bool,
    }

    struct Reader<'a> {
        rest: &'a str,
    }

    impl<'a> Reader<'a> {
        /// The next tag, skipping the declaration, the doctype, comments and
        /// the text between tags.
        fn tag(&mut self) -> Option<Tag<'a>> {
            loop {
                let at = self.rest.find('<')?;
                self.rest = &self.rest[at..];
                if let Some(after) = self.rest.strip_prefix("<!--") {
                    self.rest = &after[after.find("-->")? + 3..];
                    continue;
                }
                let end = self.rest.find('>')?;
                let inner = &self.rest[1..end];
                self.rest = &self.rest[end + 1..];
                if inner.starts_with('?') || inner.starts_with('!') {
                    continue;
                }
                let closing = inner.starts_with('/');
                let empty = inner.ends_with('/');
                let name = inner.trim_start_matches('/').trim_end_matches('/').split_whitespace().next()?;
                return Some(Tag { name, closing, empty });
            }
        }

        /// The text up to the closing tag `</name>`, with its entities decoded.
        fn text(&mut self, name: &str) -> Option<String> {
            let close = format!("</{name}>");
            let at = self.rest.find(&close)?;
            let raw = &self.rest[..at];
            self.rest = &self.rest[at + close.len()..];
            decode(raw)
        }

        /// The text of the element `tag` opens (empty for `<x/>`).
        fn body(&mut self, tag: &Tag) -> Option<String> {
            if tag.empty {
                Some(String::new())
            } else {
                self.text(tag.name)
            }
        }

        fn value(&mut self, tag: Tag<'a>) -> Option<Value> {
            if tag.closing {
                return None;
            }
            Some(match tag.name {
                "string" => Value::String(self.body(&tag)?),
                "integer" => Value::Integer(self.body(&tag)?.trim().parse().ok()?),
                "real" => Value::Real(self.body(&tag)?.trim().parse().ok()?),
                "true" | "false" => self.body(&tag).map(|_| Value::Bool(tag.name == "true"))?,
                "date" => self.body(&tag).map(|_| Value::Date)?,
                "data" => self.body(&tag).map(|_| Value::Data)?,
                "array" => {
                    let mut items = Vec::new();
                    if !tag.empty {
                        loop {
                            let next = self.tag()?;
                            if next.closing {
                                break;
                            }
                            items.push(self.value(next)?);
                        }
                    }
                    Value::Array(items)
                }
                "dict" => {
                    let mut entries = Vec::new();
                    if !tag.empty {
                        loop {
                            let next = self.tag()?;
                            if next.closing {
                                break;
                            }
                            if next.name != "key" {
                                return None;
                            }
                            let key = self.body(&next)?;
                            let value = self.tag()?;
                            entries.push((key, self.value(value)?));
                        }
                    }
                    Value::Dict(entries)
                }
                _ => return None,
            })
        }
    }

    /// `&lt;` and the other entities, and character references.
    fn decode(raw: &str) -> Option<String> {
        let mut out = String::with_capacity(raw.len());
        let mut rest = raw;
        while let Some(at) = rest.find('&') {
            out.push_str(&rest[..at]);
            let end = rest[at..].find(';')? + at;
            let c = match &rest[at + 1..end] {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                entity => {
                    let code = match entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => entity.strip_prefix('#')?.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            out.push(c);
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        Some(out)
    }

    pub fn parse(text: &str) -> Option<Value> {
        let mut reader = Reader { rest: text };
        let plist = reader.tag()?;
        if plist.name != "plist" || plist.closing || plist.empty {
            return None;
        }
        let first = reader.tag()?;
        let value = reader.value(first)?;
        let end = reader.tag()?;
        (end.closing && end.name == "plist").then_some(value)
    }
}

/// The binary form (`bplist00`): objects found through an offset table that
/// the 32-byte trailer describes.
mod binary {
    use super::Value;
    use std::cell::Cell;

    /// How many objects one file may expand into. Shared references make a
    /// tree that grows exponentially with the file; a launchd job has a few
    /// dozen objects.
    const OBJECT_BUDGET: usize = 100_000;

    struct Doc<'a> {
        bytes: &'a [u8],
        offsets: Vec<usize>,
        ref_size: usize,
        /// Objects still allowed to be read.
        budget: Cell<usize>,
    }

    /// A big-endian unsigned number of `size` bytes (at most 8) at `at`.
    fn number(bytes: &[u8], at: usize, size: usize) -> Option<u64> {
        if size > 8 {
            return None;
        }
        let slice = bytes.get(at..at.checked_add(size)?)?;
        Some(slice.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b)))
    }

    impl Doc<'_> {
        /// The count of a string, data, array or dictionary at `at` (in the
        /// marker's low nibble, or an integer object right after it) and
        /// where its contents start.
        fn count(&self, at: usize, low: usize) -> Option<(usize, usize)> {
            if low != 0x0f {
                return Some((low, at + 1));
            }
            let int = *self.bytes.get(at + 1)?;
            if int >> 4 != 0x1 {
                return None;
            }
            let size = 1usize << (int & 0x0f);
            Some((usize::try_from(number(self.bytes, at + 2, size)?).ok()?, at + 2 + size))
        }

        /// The object `index`; `depth` stops a file whose objects loop.
        fn object(&self, index: usize, depth: usize) -> Option<Value> {
            if depth > 64 {
                return None;
            }
            self.budget.set(self.budget.get().checked_sub(1)?);
            let at = *self.offsets.get(index)?;
            let marker = *self.bytes.get(at)?;
            let (kind, low) = (marker >> 4, usize::from(marker & 0x0f));
            Some(match kind {
                0x0 => match marker {
                    0x08 => Value::Bool(false),
                    0x09 => Value::Bool(true),
                    _ => return None,
                },
                0x1 => {
                    let size = 1usize << low;
                    let n = number(self.bytes, at + 1, size)?;
                    // Eight bytes are signed; fewer are not.
                    Value::Integer(if size == 8 { n as i64 } else { i64::try_from(n).ok()? })
                }
                0x2 => {
                    let n = number(self.bytes, at + 1, 1usize << low)?;
                    Value::Real(match low {
                        2 => f64::from(f32::from_bits(n as u32)),
                        3 => f64::from_bits(n),
                        _ => return None,
                    })
                }
                0x3 => Value::Date,
                0x4 => {
                    let (len, from) = self.count(at, low)?;
                    self.bytes.get(from..from.checked_add(len)?)?;
                    Value::Data
                }
                0x5 => {
                    let (len, from) = self.count(at, low)?;
                    let raw = self.bytes.get(from..from.checked_add(len)?)?;
                    Value::String(raw.iter().map(|&b| char::from(b)).collect())
                }
                0x6 => {
                    let (len, from) = self.count(at, low)?;
                    let raw = self.bytes.get(from..from.checked_add(len.checked_mul(2)?)?)?;
                    let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                    Value::String(String::from_utf16(&units).ok()?)
                }
                0xa => {
                    let (len, from) = self.count(at, low)?;
                    Value::Array((0..len).map(|i| self.reference(self.slot(from, i)?, depth)).collect::<Option<Vec<_>>>()?)
                }
                0xd => {
                    let (len, from) = self.count(at, low)?;
                    let mut entries = Vec::with_capacity(len.min(4096));
                    for i in 0..len {
                        let Value::String(key) = self.reference(self.slot(from, i)?, depth)? else { return None };
                        entries.push((key, self.reference(self.slot(from, len.checked_add(i)?)?, depth)?));
                    }
                    Value::Dict(entries)
                }
                _ => return None,
            })
        }

        /// Where the `i`-th reference after `from` sits, or `None` past the
        /// addressable range.
        fn slot(&self, from: usize, i: usize) -> Option<usize> {
            from.checked_add(i.checked_mul(self.ref_size)?)
        }

        /// The object the reference at `at` points to.
        fn reference(&self, at: usize, depth: usize) -> Option<Value> {
            let index = usize::try_from(number(self.bytes, at, self.ref_size)?).ok()?;
            self.object(index, depth + 1)
        }
    }

    pub fn parse(bytes: &[u8]) -> Option<Value> {
        let trailer = bytes.len().checked_sub(32)?;
        if trailer < 8 {
            return None;
        }
        let offset_size = usize::from(bytes[trailer + 6]);
        let ref_size = usize::from(bytes[trailer + 7]);
        let count = usize::try_from(number(bytes, trailer + 8, 8)?).ok()?;
        let top = usize::try_from(number(bytes, trailer + 16, 8)?).ok()?;
        let table = usize::try_from(number(bytes, trailer + 24, 8)?).ok()?;
        if offset_size == 0 || ref_size == 0 || count.checked_mul(offset_size)?.checked_add(table)? > trailer {
            return None;
        }
        let offsets = (0..count).map(|i| number(bytes, table + i * offset_size, offset_size).and_then(|n| usize::try_from(n).ok())).collect::<Option<Vec<_>>>()?;
        if offsets.iter().any(|&o| o >= table) {
            return None;
        }
        Doc { bytes, offsets, ref_size, budget: Cell::new(OBJECT_BUDGET) }.object(top, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(rel: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/macos/launchd").join(rel)).unwrap()
    }

    #[test]
    fn an_xml_property_list_gives_its_strings_arrays_and_booleans_with_entities_decoded() {
        let job = parse(&fixture("Library/LaunchDaemons/com.example.helper.plist")).unwrap();
        assert_eq!(job.get("Label").and_then(Value::as_str), Some("com.example.helper"));
        let args: Vec<_> = job.get("ProgramArguments").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_str).collect();
        assert_eq!(args, ["/Applications/Example & Co.app/Contents/MacOS/Helper", "--daemon"]);
        assert_eq!(job.get("RunAtLoad").and_then(Value::as_bool), Some(true));
        assert_eq!(job.get("Missing"), None);
    }

    #[test]
    fn a_binary_property_list_reads_as_the_same_tree() {
        let job = parse(&fixture("System/Library/LaunchDaemons/com.apple.mDNSResponder.plist")).unwrap();
        assert_eq!(job.get("Label").and_then(Value::as_str), Some("com.apple.mDNSResponder.reloaded"));
        assert_eq!(job.get("ProgramArguments").and_then(Value::as_array).map(|a| a.to_vec()), Some(vec![Value::String("/usr/sbin/mDNSResponder".into())]));
        assert_eq!(job.get("EnablePressuredExit"), Some(&Value::Bool(false)));
        assert_eq!(job.get("SockPathMode"), Some(&Value::Integer(438)));
        assert_eq!(job.get("Weight"), Some(&Value::Real(1.5)));
        assert_eq!(job.get("Blob"), Some(&Value::Data));
    }

    #[test]
    fn xml_numbers_unicode_and_empty_elements_are_read() {
        let text = "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>n</key><integer>-7</integer><key>r</key><real>2.5</real>\
                    <key>s</key><string>caf&#233; &#x2713; &lt;b&gt;</string><key>e</key><string/><key>a</key><array/><key>d</key><dict/>\
                    <key>t</key><date>2020-01-01T00:00:00Z</date></dict></plist>";
        let v = parse(text.as_bytes()).unwrap();
        assert_eq!(v.get("n"), Some(&Value::Integer(-7)));
        assert_eq!(v.get("r"), Some(&Value::Real(2.5)));
        assert_eq!(v.get("s").and_then(Value::as_str), Some("café ✓ <b>"));
        assert_eq!(v.get("e").and_then(Value::as_str), Some(""));
        assert_eq!(v.get("a"), Some(&Value::Array(Vec::new())));
        assert_eq!(v.get("d"), Some(&Value::Dict(Vec::new())));
        assert_eq!(v.get("t"), Some(&Value::Date));
    }

    /// A binary property list of `objects` (each already encoded), with
    /// one-byte offsets and references, whose top object is the first.
    fn bplist(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for o in objects {
            offsets.push(out.len());
            out.extend_from_slice(o);
        }
        let table = out.len();
        out.extend(offsets.iter().map(|&o| u8::try_from(o).unwrap()));
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 1]);
        out.extend_from_slice(&(objects.len() as u64).to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out.extend_from_slice(&(table as u64).to_be_bytes());
        out
    }

    #[test]
    fn a_binary_list_whose_shared_references_expand_past_the_budget_is_none() {
        // Object i is an array holding object i + 1 twice, so the tree the
        // last string expands into has 2^20 leaves from 22 objects.
        let mut objects: Vec<Vec<u8>> = (0..21u8).map(|i| vec![0xa2, i + 1, i + 1]).collect();
        objects.push(vec![0x51, b'x']);
        assert!(parse(&bplist(&objects)).is_none());
        // A small shared tree still reads.
        let mut small: Vec<Vec<u8>> = (0..3u8).map(|i| vec![0xa2, i + 1, i + 1]).collect();
        small.push(vec![0x51, b'x']);
        assert!(parse(&bplist(&small)).is_some());
    }

    #[test]
    fn a_binary_dictionary_whose_count_overflows_the_reference_offsets_is_none() {
        // A dictionary claiming u64::MAX entries: its value references would
        // sit past the end of memory.
        let mut dict = vec![0xdf, 0x13];
        dict.extend_from_slice(&u64::MAX.to_be_bytes());
        dict.extend_from_slice(&[1, 1]);
        assert_eq!(parse(&bplist(&[dict, vec![0x51, b'k']])), None);
    }

    #[test]
    fn something_that_is_not_a_property_list_or_is_cut_short_is_none() {
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"hello"), None);
        assert_eq!(parse(b"<plist><dict><key>a</key>"), None);
        let binary = fixture("System/Library/LaunchDaemons/com.apple.mDNSResponder.plist");
        assert_eq!(parse(&binary[..binary.len() - 10]), None);
        assert_eq!(parse(&binary[..40]), None);
    }
}
