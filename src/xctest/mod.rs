//! Metadata discovery and bounded execution of Objective-C simulator tests.
mod chained;
mod cpu;
mod dyld;
mod image;
mod runtime;

use std::collections::BTreeSet;
use std::io::Write;
use std::ops::Range;

use dyld::Import;
use image::{overlaps, Image};

pub use image::MAX_IMAGE_BYTES;

type Result<T> = std::result::Result<T, String>;

pub use runtime::Environment;

/// Launches an isolated app instance for one guest UI test method.
pub trait Application {
    /// Returns after the app has created its visible window.
    fn launch(&self) -> Result<Box<dyn Window>>;
}

/// Synchronous view of the buttons in one retained app window.
pub trait Window {
    /// Stable provider identities and current ASCII labels in the live tree.
    fn buttons(&self) -> &[(u64, String)];
    /// Hit-test the selected button, invoke its action and refresh the tree.
    fn tap(&mut self, button: u64) -> Result<()>;
    /// End the session and check the provider's exit status.
    fn finish(self: Box<Self>) -> Result<()>;
}

enum MethodError {
    Unsupported(String),
    RequiredElement(String),
}

impl From<&str> for MethodError {
    fn from(error: &str) -> Self {
        Self::Unsupported(error.to_owned())
    }
}

impl From<String> for MethodError {
    fn from(error: String) -> Self {
        Self::Unsupported(error)
    }
}

type MethodResult<T> = std::result::Result<T, MethodError>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Purpose {
    List,
    Execute,
}

fn require(ok: bool, message: &str) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}

struct Method<'a> {
    class: &'a str,
    name: &'a str,
    isa: u64,
    sel: u64,
    imp: u64,
}

impl Image {
    fn methods(&self) -> Result<Vec<Method<'_>>> {
        let classes = &self.section("__objc_classlist")?.vm;
        require(
            classes.start % 8 == 0
                && (8..=256 * 8).contains(&(classes.end - classes.start))
                && (classes.end - classes.start) % 8 == 0,
            "invalid class list",
        )?;
        let mut methods = Vec::new();
        let mut labels = BTreeSet::new();
        let mut class_names = BTreeSet::new();
        let mut metadata = Vec::new();
        let mut method_count = 0;
        for slot in classes.clone().step_by(8) {
            let isa = self.rebased_pointer(slot)?;
            require(
                isa % 8 == 0
                    && self.contains("__objc_data", isa, 40)
                    && self.imports.get(&(isa + 8)) == Some(&Import::Case),
                "requires direct XCTestCase subclass",
            )?;
            claim_metadata(&mut metadata, isa..isa + 40)?;
            let meta = self.rebased_pointer(isa)?;
            // The classic fixture declares XCTestCase as the root. SDK builds
            // bind the metaclass's isa to NSObject and its superclass to XCTestCase.
            let root = self.imports.get(&meta);
            require(
                meta % 8 == 0
                    && self.contains("__objc_data", meta, 40)
                    && (root == Some(&Import::Metaclass)
                        || (self.accepts_sdk_layout() && root == Some(&Import::NSObjectMeta)))
                    && self.imports.get(&(meta + 8)) == Some(&Import::Metaclass),
                "invalid metaclass",
            )?;
            claim_metadata(&mut metadata, meta..meta + 40)?;
            let ro = self.class_ro(isa, 0, &mut metadata)?;
            let meta_ro = self.class_ro(meta, 1, &mut metadata)?;
            let name_sections = &["__objc_classname", "__cstring"];
            let class = self.string(self.rebased_pointer(ro + 24)?, name_sections)?;
            require(
                !class.is_empty()
                    && class == self.string(self.rebased_pointer(meta_ro + 24)?, name_sections)?,
                "class and metaclass names do not match",
            )?;
            require(class_names.insert(class), "ambiguous test class name")?;
            require(
                self.word(meta_ro + 32)? == 0,
                "class methods outside test-only profile",
            )?;
            let base = self.rebased_pointer(ro + 32)?;
            require(
                base % 4 == 0 && self.contains("__objc_methlist", base, 8),
                "missing relative method list",
            )?;
            let header = self.word(base)?;
            let count = header >> 32;
            method_count += count;
            require(
                header as u32 == 0x8000_000c
                    && count > 0
                    && method_count <= 256
                    && self.contains("__objc_methlist", base, 8 + 12 * count),
                "invalid relative method list or too many methods",
            )?;
            claim_metadata(&mut metadata, base..base + 8 + 12 * count)?;
            for i in 0..count {
                let entry = base + 8 + 12 * i;
                // Each small-method displacement is relative to its own field.
                let relative = |field| -> Result<u64> {
                    let offset =
                        i32::from_le_bytes(*self.read(field).ok_or("invalid method field")?);
                    field
                        .checked_add_signed(i64::from(offset))
                        .ok_or("invalid method displacement".into())
                };
                let reference = relative(entry)?;
                require(
                    reference % 8 == 0 && self.contains("__objc_selrefs", reference, 8),
                    "invalid selector reference",
                )?;
                let sel = self.rebased_pointer(reference)?;
                let name = self.string(sel, &["__objc_methname"])?;
                let signature =
                    self.string(relative(entry + 4)?, &["__objc_methtype", "__cstring"])?;
                let imp = relative(entry + 8)?;
                require(
                    self.is_function_start(imp),
                    "invalid method implementation: expected a function start",
                )?;
                if !name.starts_with("test") || name.contains(':') || signature != "v16@0:8" {
                    if self.purpose == Purpose::List {
                        continue;
                    }
                    return Err(format!(
                        "{class}.{name} outside test-only instance-method profile"
                    ));
                }
                require(labels.insert((class, name)), "ambiguous test method")?;
                methods.push(Method {
                    class,
                    name,
                    isa,
                    sel,
                    imp,
                });
            }
        }
        Ok(methods)
    }

    fn class_ro(&self, class: u64, flags: u32, metadata: &mut Vec<Range<u64>>) -> Result<u64> {
        require(
            self.imports.get(&(class + 16)) == Some(&Import::Cache) && self.word(class + 24)? == 0,
            "invalid Objective-C class cache",
        )?;
        let ro = self.rebased_pointer(class + 32)?;
        require(
            ro % 8 == 0 && self.contains("__objc_const", ro, 72),
            "invalid or tagged class_ro_t pointer",
        )?;
        claim_metadata(metadata, ro..ro + 72)?;
        let flags_and_start = self.word(ro)?;
        let size_and_reserved = self.word(ro + 8)?;
        require(
            // RO_IS_ARC affects ownership during execution, not the file layout.
            (flags_and_start as u32 == flags
                || (self.accepts_sdk_layout() && flags_and_start as u32 == (flags | 0x80)))
                && size_and_reserved >> 32 == 0,
            "unsupported class_ro_t flags or reserved field",
        )?;
        require(
            flags_and_start >> 32 == size_and_reserved
                && self.word(ro + 16)? == 0
                && self.word(ro + 48)? == 0
                && self.word(ro + 56)? == 0,
            "instance variables outside test-only profile",
        )?;
        require(
            self.word(ro + 40)? == 0 && self.word(ro + 64)? == 0,
            "protocols and properties outside test-only profile",
        )?;
        Ok(ro)
    }

    fn literal(&self, ptr: u64) -> Result<&str> {
        require(
            self.contains("__cfstring", ptr, 32)
                && self.imports.get(&ptr) == Some(&Import::StringClass)
                && self.word(ptr + 8)? == 0x7c8,
            "expected constant ASCII NSString",
        )?;
        let text = self.string(self.rebased_pointer(ptr + 16)?, &["__cstring"])?;
        require(
            self.word(ptr + 24)? == text.len() as u64,
            "invalid constant NSString length",
        )?;
        Ok(text)
    }
}

fn claim_metadata(metadata: &mut Vec<Range<u64>>, range: Range<u64>) -> Result<()> {
    require(
        !metadata.iter().any(|existing| overlaps(existing, &range)),
        "overlapping Objective-C metadata records",
    )?;
    metadata.push(range);
    Ok(())
}

/// Discovers methods from a linked MH_BUNDLE and reports each result to `out`.
/// Returns process status 0 (pass), 1 (test failure), or 2 (unsupported
/// execution). Bundle-loading and output errors are returned to the caller.
pub fn run(bytes: &[u8], max_steps: u64, out: &mut impl Write) -> Result<u8> {
    run_with_env(bytes, max_steps, &Environment::default(), out)
}

/// Runs the suite with an explicit, read-only guest environment.
pub fn run_with_env(
    bytes: &[u8],
    max_steps: u64,
    env: &Environment,
    out: &mut impl Write,
) -> Result<u8> {
    run_suite(bytes, max_steps, env, None, out)
}

/// Runs a suite with a provider available to compiled XCUIApplication calls.
pub fn run_suite(
    bytes: &[u8],
    max_steps: u64,
    env: &Environment,
    app: Option<&dyn Application>,
    out: &mut impl Write,
) -> Result<u8> {
    let image = Image::load(bytes, Purpose::Execute)?;
    let methods = image.methods()?;
    let total = methods.len();
    let (mut passed, mut failed, mut unsupported) = (0, 0, 0);
    for method in methods {
        let mut diagnostics = Vec::new();
        let outcome = match cpu::execute(
            &image,
            &method,
            max_steps.min(1024),
            env,
            app,
            &mut diagnostics,
        ) {
            Ok(steps) if diagnostics.is_empty() => {
                passed += 1;
                format!("PASS {}.{} steps={steps}", method.class, method.name)
            }
            Ok(steps) => {
                failed += 1;
                format!("FAIL {}.{} steps={steps}", method.class, method.name)
            }
            Err(MethodError::RequiredElement(reason)) => {
                failed += 1;
                diagnostics.push(reason);
                format!("FAIL {}.{}", method.class, method.name)
            }
            Err(MethodError::Unsupported(reason)) => {
                unsupported += 1;
                format!("UNSUPPORTED {}.{}: {reason}", method.class, method.name)
            }
        };
        writeln!(out, "{}", outcome.escape_debug()).map_err(|e| e.to_string())?;
        for line in diagnostics {
            writeln!(out, "  {}", line.escape_debug()).map_err(|e| e.to_string())?;
        }
    }
    writeln!(
        out,
        "total={total} passed={passed} failed={failed} unsupported={unsupported}"
    )
    .map_err(|e| e.to_string())?;
    Ok(if unsupported > 0 {
        2
    } else if failed > 0 {
        1
    } else {
        0
    })
}

/// Lists validated direct Objective-C test methods in metadata order.
/// The complete method list is checked before writing the first name.
pub fn list(bytes: &[u8], out: &mut impl Write) -> Result<()> {
    let image = Image::load(bytes, Purpose::List)?;
    for method in image.methods()? {
        writeln!(
            out,
            "{}.{}",
            method.class.escape_debug(),
            method.name.escape_debug()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod metadata_tests {
    use super::claim_metadata;

    #[test]
    fn metadata_records_can_touch_but_cannot_share_bytes() {
        let mut records = Vec::new();
        claim_metadata(&mut records, 8..48).unwrap();
        claim_metadata(&mut records, 48..88).unwrap();
        assert!(claim_metadata(&mut records, 8..48).is_err());
        assert!(claim_metadata(&mut records, 40..80).is_err());
    }
}
