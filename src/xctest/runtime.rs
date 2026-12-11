//! Per-invocation models of the external calls made by synchronous logic tests.
use std::collections::BTreeMap;

use crate::interpreter::{stack_access, Cpu, STACK_BASE, STACK_END};

use super::{require, Application, Image, Import, MethodError, MethodResult, Result, Window};

pub(super) const INSTANCE: u64 = 0x3000_0000;
const ENV_BASE: u64 = 0x3100_0000;
const OBJECT_BASE: u64 = 0x3200_0000;

/// Explicit guest environment. Values are immutable, NUL-terminated guest bytes.
#[derive(Default)]
pub struct Environment {
    entries: BTreeMap<String, u64>,
    bytes: Vec<u8>,
}

impl Environment {
    /// Adds one ASCII key and value. Duplicate keys are rejected.
    pub fn insert(&mut self, key: &str, value: &str) -> Result<()> {
        require(
            !key.is_empty()
                && key.len() <= 1024
                && key.is_ascii()
                && !key.contains(['=', '\0'])
                && value.len() <= 1024
                && value.is_ascii()
                && !value.contains('\0'),
            "invalid guest environment key or value",
        )?;
        require(
            self.entries.len() < 256 && self.bytes.len() + value.len() < 65536,
            "guest environment too large",
        )?;
        require(
            !self.entries.contains_key(key),
            "duplicate guest environment key",
        )?;
        self.entries
            .insert(key.to_owned(), ENV_BASE + self.bytes.len() as u64);
        self.bytes.extend_from_slice(value.as_bytes());
        self.bytes.push(0);
        Ok(())
    }

    /// Returns whether the guest environment contains no keys.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn read<const N: usize>(&self, addr: u64) -> Option<&[u8; N]> {
        self.tail(addr)?.get(..N)?.try_into().ok()
    }

    fn tail(&self, addr: u64) -> Option<&[u8]> {
        self.bytes
            .get(usize::try_from(addr.checked_sub(ENV_BASE)?).ok()?..)
    }
}

fn ascii_string(bytes: &[u8]) -> Result<&str> {
    let len = bytes
        .iter()
        .take(1025)
        .position(|&b| b == 0)
        .ok_or("unterminated guest string")?;
    require(bytes[..len].is_ascii(), "non-ASCII guest string")?;
    std::str::from_utf8(&bytes[..len]).map_err(|e| e.to_string())
}

fn c_string<'a>(
    image: &'a Image,
    env: &'a Environment,
    cpu: &'a Cpu,
    addr: u64,
) -> Result<&'a str> {
    if let Some(bytes) = env.tail(addr) {
        return ascii_string(bytes);
    }
    if (STACK_BASE..STACK_END).contains(&addr) {
        return ascii_string(&cpu.stack[(addr - STACK_BASE) as usize..]);
    }
    image.string(addr, &["__cstring", "__objc_methtype"])
}

fn atoi(input: &str) -> Result<i32> {
    let s = input.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '\x0b');
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 {
        return Ok(0);
    }
    s[..s.len() - digits.len() + len]
        .parse()
        .map_err(|_| "atoi outside signed int".into())
}

pub(super) const LABEL_BASE: u64 = 0x3300_0000;

enum Value {
    UninitializedApp,
    Application,
    LaunchedApp,
    Buttons,
    Button(u64),
    Label(u64),
    Boxed(i32),
    Description(i32),
    EqualityFormat,
    Detail(String),
}

pub(super) struct Runtime<'a> {
    provider: Option<&'a dyn Application>,
    window: Option<Box<dyn Window>>,
    pub label_bytes: Vec<u8>,
    objects: BTreeMap<u64, (Value, bool)>,
    next_id: u64,
}

impl<'a> Runtime<'a> {
    pub fn new(provider: Option<&'a dyn Application>) -> Self {
        Self {
            provider,
            window: None,
            label_bytes: Vec::new(),
            next_id: 0,
            objects: BTreeMap::new(),
        }
    }

    pub fn close(self) -> Result<()> {
        self.window.map_or(Ok(()), |window| window.finish())
    }

    fn app_object(&mut self, class: u64, value: Value) -> Result<u64> {
        require(
            class == Import::AppClass.token(),
            "unsupported allocation class",
        )?;
        require(
            self.provider.is_some(),
            "XCUIApplication requires --app and --profile",
        )?;
        Ok(self.allocate(value))
    }

    fn window(&mut self) -> Result<&mut (dyn Window + 'static)> {
        self.window
            .as_deref_mut()
            .ok_or("UI query requires a launched application".into())
    }

    fn select(&mut self, label: Option<&str>) -> MethodResult<u64> {
        let mut matches = self
            .window()?
            .buttons()
            .iter()
            .filter(|(_, title)| label.map_or(true, |query| query == title));
        let first = matches.next().map(|(id, _)| *id);
        if let Some(id) = first {
            if matches.next().is_none() {
                return Ok(self.allocate(Value::Button(id)));
            }
        }
        let query = label.map_or_else(
            || "sole button".to_owned(),
            |s| format!("button with label `{s}`"),
        );
        let reason = if first.is_some() {
            "ambiguous"
        } else {
            "missing"
        };
        Err(MethodError::RequiredElement(format!(
            "{reason} required element: {query}"
        )))
    }

    fn allocate(&mut self, value: Value) -> u64 {
        // Every allocation consumes a dispatch step in the method's budget.
        let id = OBJECT_BASE + 8 * self.next_id;
        self.next_id += 1;
        self.objects.insert(id, (value, false));
        id
    }

    fn value(&self, id: u64) -> Result<&Value> {
        self.objects
            .get(&id)
            .map(|(v, _)| v)
            .ok_or("unknown or released guest object".into())
    }

    fn release(&mut self, id: u64) -> Result<()> {
        if id == 0 {
            return Ok(());
        }
        require(
            matches!(self.objects.remove(&id), Some((_, true))),
            "unbalanced guest release",
        )
    }

    pub fn finish(&self, cpu: &Cpu) -> Result<()> {
        require(
            cpu.registers[31] == STACK_END,
            "unrestored guest stack pointer",
        )?;
        require(
            self.objects.values().all(|(_, retained)| !retained),
            "unbalanced ownership at method return",
        )
    }

    fn message(
        &mut self,
        cpu: &mut Cpu,
        image: &Image,
        env: &Environment,
        failures: &mut Vec<String>,
    ) -> MethodResult<u64> {
        let [receiver, cmd, first, second, line, expected, ..] = cpu.registers;
        let selector = image.string(cmd, &["__objc_methname"])?;
        let object = self.objects.get(&receiver).map(|(value, _)| value);
        match (selector, object) {
            ("alloc", _) if receiver == Import::AppClass.token() => {
                Ok(self.app_object(receiver, Value::UninitializedApp)?)
            }
            ("init", Some(Value::UninitializedApp)) => {
                self.objects.insert(receiver, (Value::Application, false));
                Ok(receiver)
            }
            ("launch", Some(Value::Application)) => {
                require(
                    self.window.is_none(),
                    "only one launch per method is supported",
                )?;
                self.window = Some(self.provider.ok_or("missing UI provider")?.launch()?);
                self.objects.insert(receiver, (Value::LaunchedApp, false));
                Ok(0)
            }
            ("buttons", Some(Value::LaunchedApp)) => Ok(self.allocate(Value::Buttons)),
            ("objectForKeyedSubscript:", Some(Value::Buttons)) => {
                self.select(Some(image.literal(first)?))
            }
            ("element", Some(Value::Buttons)) => self.select(None),
            ("tap", Some(Value::Button(id))) => {
                let id = *id;
                if let Err(error) = self.window()?.tap(id) {
                    // An interrupted exchange cannot be finished gracefully.
                    drop(self.window.take());
                    return Err(error.into());
                }
                Ok(0)
            }
            ("label", Some(Value::Button(id))) => {
                let id = *id;
                let (_, text) = self
                    .window()?
                    .buttons()
                    .iter()
                    .find(|(button, _)| *button == id)
                    .ok_or_else(|| {
                        MethodError::RequiredElement("selected button is missing".into())
                    })?;
                require(
                    text.len() <= 159 && text.is_ascii() && !text.contains('\0'),
                    "invalid live button label",
                )?;
                let text = text.clone();
                let addr = LABEL_BASE + self.label_bytes.len() as u64;
                self.label_bytes.extend_from_slice(text.as_bytes());
                self.label_bytes.push(0);
                Ok(self.allocate(Value::Label(addr)))
            }
            ("UTF8String", Some(Value::Label(addr))) => Ok(*addr),
            ("recordFailureWithDescription:inFile:atLine:expected:", _) if receiver == INSTANCE => {
                let desc = image.literal(first)?;
                let file = image.literal(second)?;
                failures.push(format!(
                    "{file}:{line}: {desc} (expected={})",
                    expected as u8 != 0
                ));
                Ok(0)
            }
            ("value:withObjCType:", _) if image.chained && receiver == Import::NSValue.token() => {
                require(
                    c_string(image, env, cpu, second)? == "i",
                    "unsupported boxed value type",
                )?;
                let bytes = stack_access(&mut cpu.stack, first)
                    .map(|v| *v)
                    .or_else(|| image.guest_read(first).copied())
                    .or_else(|| env.read(first).copied())
                    .ok_or("invalid boxed int address")?;
                Ok(self.allocate(Value::Boxed(i32::from_le_bytes(bytes))))
            }
            ("stringWithFormat:", _) if image.chained && receiver == Import::NSString.token() => {
                require(
                    matches!(self.value(first)?, Value::EqualityFormat),
                    "unsupported string format",
                )?;
                // Darwin ARM64 passes the variadic objects consecutively on the stack.
                let args = stack_access::<32>(&mut cpu.stack, cpu.registers[31])
                    .ok_or("invalid variadic arguments")?;
                let mut slots = [0; 4];
                for (slot, bytes) in slots.iter_mut().zip(args.chunks_exact(8)) {
                    *slot = u64::from_le_bytes(bytes.try_into().unwrap());
                }
                let [lhs, rhs, left, right] = slots;
                let (lhs, rhs) = (image.literal(lhs)?, image.literal(rhs)?);
                let (Value::Description(left), Value::Description(right)) =
                    (self.value(left)?, self.value(right)?)
                else {
                    return Err("invalid equality value descriptions".into());
                };
                let detail = format!(
                    r#"(({lhs}) equal to ({rhs})) failed: ("{left}") is not equal to ("{right}")"#
                );
                Ok(self.allocate(Value::Detail(detail)))
            }
            _ => Err(format!("unsupported selector {selector} for receiver {receiver:#x}").into()),
        }
    }

    pub fn dispatch(
        &mut self,
        import: Import,
        cpu: &mut Cpu,
        image: &Image,
        env: &Environment,
        failures: &mut Vec<String>,
    ) -> MethodResult<()> {
        let [a, b, c, d, e, f, ..] = cpu.registers;
        let sp = cpu.registers[31];
        require(
            (STACK_BASE..=STACK_END).contains(&sp) && sp % 16 == 0,
            "invalid call stack pointer",
        )?;
        let result = match import {
            Import::AllocInit => self.app_object(a, Value::Application)?,
            Import::Getenv => {
                let argument = c_string(image, env, cpu, a)?;
                // Darwin ends the requested variable name at the first equals sign.
                let key = argument.split_once('=').map_or(argument, |(name, _)| name);
                env.entries.get(key).copied().unwrap_or(0)
            }
            Import::Atoi => u64::from(atoi(c_string(image, env, cpu, a)?)? as u32),
            Import::Message => self.message(cpu, image, env, failures)?,
            Import::Description => {
                let Value::Boxed(n) = self.value(a)? else {
                    return Err("expected boxed integer".into());
                };
                self.allocate(Value::Description(*n))
            }
            Import::Format => {
                require((a, b) == (5, 0), "unsupported XCTest failure format")?;
                self.allocate(Value::EqualityFormat)
            }
            Import::Handler => {
                require(
                    a == 0 && b == 1 && d > 0,
                    "unsupported XCTest failure handler arguments",
                )?;
                let file = c_string(image, env, cpu, c)?;
                let message = image.literal(f)?;
                require(
                    !message.contains('%'),
                    "unsupported variadic XCTest message",
                )?;
                let Value::Detail(detail) = self.value(e)? else {
                    return Err("expected formatted assertion detail".into());
                };
                failures.push(format!("{file}:{d}: {detail} - {message}"));
                0
            }
            Import::RetainAutoreleased => {
                if a != 0 {
                    let (_, retained) = self
                        .objects
                        .get_mut(&a)
                        .ok_or("unknown autoreleased object")?;
                    require(!*retained, "repeated autorelease claim")?;
                    *retained = true;
                }
                a
            }
            Import::Release => {
                self.release(a)?;
                0
            }
            Import::StoreStrong => {
                require(b == 0 && a % 8 == 0, "unsupported strong assignment")?;
                let slot = stack_access(&mut cpu.stack, a).ok_or("invalid strong slot")?;
                self.release(u64::from_le_bytes(*slot))?;
                *slot = [0; 8];
                0
            }
            _ => return Err("uncallable guest import".into()),
        };
        cpu.registers[0] = result;
        Ok(())
    }
}
