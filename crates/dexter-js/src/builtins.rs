//! Standard library subset: numbers, strings, Math, JSON, Map, Set,
//! errors and timers. Everything is deterministic except timer delays,
//! which use the host's monotonic clock. Math.random uses a per-page
//! xorshift generator with a fixed seed and is not suitable for secrets.
use super::*;

const GLOBALS: [&str; 29] = [
    "RegExp",
    "Object",
    "Array",
    "Promise",
    "Number",
    "String",
    "Boolean",
    "Math",
    "JSON",
    "Map",
    "Set",
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
    "parseInt",
    "parseFloat",
    "isNaN",
    "isFinite",
    "queueMicrotask",
    "setTimeout",
    "setInterval",
    "clearTimeout",
    "clearInterval",
    "Event",
    "Function",
    "Symbol",
    "structuredClone",
];
const STATICS: &[&str] = &[
    "\0finally",
    "\0settle",
    "\0resume",
    "\0step",
    "Math.abs",
    "Math.floor",
    "Math.ceil",
    "Math.round",
    "Math.trunc",
    "Math.sign",
    "Math.min",
    "Math.max",
    "Math.pow",
    "Math.sqrt",
    "Math.cbrt",
    "Math.random",
    "Math.sin",
    "Math.cos",
    "Math.tan",
    "Math.atan",
    "Math.atan2",
    "Math.asin",
    "Math.acos",
    "Math.log",
    "Math.log2",
    "Math.log10",
    "Math.exp",
    "Math.hypot",
    "Math.fround",
    "Math.clz32",
    "Number.isInteger",
    "Number.isSafeInteger",
    "Number.isFinite",
    "Number.isNaN",
    "Number.parseFloat",
    "Number.parseInt",
    "Object.keys",
    "Object.values",
    "Object.entries",
    "Object.assign",
    "Object.create",
    "Object.getPrototypeOf",
    "Object.fromEntries",
    "Object.freeze",
    "Object.is",
    "Object.getOwnPropertyNames",
    "Array.isArray",
    "Array.from",
    "Array.of",
    "Promise.resolve",
    "Promise.reject",
    "Promise.all",
    "Promise.allSettled",
    "Promise.race",
    "Promise.any",
    "JSON.stringify",
    "JSON.parse",
    "String.fromCharCode",
    "String.fromCodePoint",
    "String.raw",
    "Symbol.iterator",
];
const ERRORS: [&str; 5] = [
    "Error",
    "TypeError",
    "RangeError",
    "SyntaxError",
    "ReferenceError",
];

pub(super) fn global(name: &str) -> Option<Value> {
    GLOBALS.iter().find(|g| **g == name).map(|g| Builtin(g))
}
pub(super) fn is_error(name: &str) -> bool {
    ERRORS.contains(&name)
}
pub(super) fn error_name(name: &str) -> &'static str {
    ERRORS
        .iter()
        .find(|e| **e == name)
        .copied()
        .unwrap_or("Error")
}
pub(super) fn static_property(name: &str, key: &str) -> Option<Value> {
    if key == "name" && !name.contains('.') && !name.starts_with('\0') {
        return Some(Str(name.into()));
    }
    Some(match (name, key) {
        ("Math", "PI") => Num(std::f64::consts::PI),
        ("Math", "E") => Num(std::f64::consts::E),
        ("Math", "LN2") => Num(std::f64::consts::LN_2),
        ("Math", "LN10") => Num(std::f64::consts::LN_10),
        ("Math", "SQRT2") => Num(std::f64::consts::SQRT_2),
        ("Number", "MAX_SAFE_INTEGER") => Num(9007199254740991.),
        ("Number", "MIN_SAFE_INTEGER") => Num(-9007199254740991.),
        ("Number", "EPSILON") => Num(f64::EPSILON),
        ("Number", "MAX_VALUE") => Num(f64::MAX),
        ("Number", "MIN_VALUE") => Num(5e-324),
        ("Number", "POSITIVE_INFINITY") => Num(f64::INFINITY),
        ("Number", "NEGATIVE_INFINITY") => Num(f64::NEG_INFINITY),
        ("Number", "NaN") => Num(f64::NAN),
        _ => {
            let full = format!("{name}.{key}");
            return STATICS.iter().find(|s| **s == full).map(|s| Builtin(s));
        }
    })
}

/// ECMAScript Number::toString for radix 10.
pub(crate) fn number_text(n: f64) -> Text {
    if n.is_nan() {
        return "NaN".into();
    }
    if n == 0. {
        return "0".into();
    }
    if n.is_infinite() {
        return if n < 0. { "-Infinity" } else { "Infinity" }.into();
    }
    let sign = if n < 0. { "-" } else { "" };
    // Rust prints the shortest round-trip digits in exponent form.
    let e = format!("{:e}", n.abs());
    let (mantissa, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let point = exp + 1;
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        format!(
            "{}.{}",
            &digits[..point as usize],
            &digits[point as usize..]
        )
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let e = point - 1;
        let sign = if e < 0 { '-' } else { '+' };
        if k == 1 {
            format!("{digits}e{sign}{}", e.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], e.abs())
        }
    };
    format!("{sign}{body}").into()
}

/// StringToNumber. Rejects Rust-only spellings such as "inf" or "1_0".
pub(super) fn parse_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(rest) = t.strip_prefix(prefix) {
            if rest.is_empty() {
                return f64::NAN;
            }
            let mut v = 0f64;
            for c in rest.chars() {
                match c.to_digit(radix) {
                    Some(d) => v = v * f64::from(radix) + f64::from(d),
                    None => return f64::NAN,
                }
            }
            return v;
        }
    }
    let unsigned = t.strip_prefix(['+', '-']).unwrap_or(t);
    if unsigned == "Infinity" {
        return if t.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if !unsigned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'))
        || !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
        || unsigned == "."
    {
        return f64::NAN;
    }
    t.parse().unwrap_or(f64::NAN)
}

fn parse_float(s: &str) -> f64 {
    let t = s.trim_start();
    let b = t.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    if t[i..].starts_with("Infinity") {
        return if t.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let start_digits = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1
        }
    }
    if i == start_digits || &t[start_digits..i] == "." {
        return f64::NAN;
    }
    if i < b.len() && matches!(b[i], b'e' | b'E') {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1
        }
        let k = j;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1
        }
        if j > k {
            i = j
        }
    }
    t[..i].parse().unwrap_or(f64::NAN)
}

fn parse_int(s: &str, radix: Option<f64>) -> f64 {
    let t = s.trim_start();
    let (neg, mut t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let mut radix = radix.map_or(0, super::int32);
    if (radix == 0 || radix == 16)
        && let Some(r) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X"))
    {
        t = r;
        radix = 16;
    }
    if radix == 0 {
        radix = 10
    }
    if !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let mut v = 0f64;
    let mut any = false;
    for c in t.chars() {
        match c.to_digit(radix as u32) {
            Some(d) => {
                v = v * f64::from(radix) + f64::from(d);
                any = true
            }
            None => break,
        }
    }
    if !any {
        return f64::NAN;
    }
    if neg { -v } else { v }
}

pub(super) fn pow(l: f64, r: f64) -> f64 {
    if r.is_nan() || (l.abs() == 1. && r.is_infinite()) {
        f64::NAN
    } else {
        l.powf(r)
    }
}

pub(super) fn utf16_slice(s: &str, start: usize, end: usize) -> Option<Text> {
    let units: Vec<u16> = s.encode_utf16().collect();
    if start >= units.len() || start >= end {
        return (start < end && start < units.len()).then(|| "".into());
    }
    Some(String::from_utf16_lossy(&units[start..end.min(units.len())]).into())
}

fn radix_text(n: f64, radix: u32) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n < 0. { "-Infinity" } else { "Infinity" }.into();
    }
    let neg = n < 0.;
    let mut int = n.abs().trunc();
    let mut frac = n.abs() - int;
    let mut digits = vec![];
    if int == 0. {
        digits.push('0');
    }
    while int >= 1. && digits.len() < 1100 {
        let d = (int % f64::from(radix)) as u32;
        digits.push(char::from_digit(d, radix).unwrap());
        int = (int / f64::from(radix)).trunc();
    }
    digits.reverse();
    let mut out: String = digits.into_iter().collect();
    if frac > 0. {
        out.push('.');
        let mut count = 0;
        while frac > 0. && count < 52 {
            frac *= f64::from(radix);
            let d = frac.trunc() as u32;
            out.push(char::from_digit(d, radix).unwrap());
            frac -= f64::from(d);
            count += 1;
        }
    }
    if neg { format!("-{out}") } else { out }
}

// Round a decimal string half-up at `places` digits after the point.
fn to_fixed(x: f64, places: usize) -> String {
    if !x.is_finite() || x.abs() >= 1e21 {
        return number_text(x).to_string();
    }
    let exact = format!("{:.*}", places + 40, x.abs());
    let (int, frac) = exact.split_once('.').unwrap();
    let mut digits: Vec<u8> = int.bytes().chain(frac[..places].bytes()).collect();
    if frac.as_bytes()[places] >= b'5' {
        let mut i = digits.len();
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let s = String::from_utf8(digits).unwrap();
    let split = s.len() - places;
    let body = if places == 0 {
        s
    } else {
        format!("{}.{}", &s[..split], &s[split..])
    };
    let zero = body.bytes().all(|b| b == b'0' || b == b'.');
    if x < 0. && !zero {
        format!("-{body}")
    } else {
        body
    }
}

fn to_precision(x: f64, p: usize) -> String {
    if !x.is_finite() || x == 0. {
        return if x == 0. {
            to_fixed(0., p - 1)
        } else {
            number_text(x).to_string()
        };
    }
    let e = format!("{:.*e}", p - 1, x.abs());
    let (m, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let sign = if x < 0. { "-" } else { "" };
    if exp < -6 || exp >= p as i32 {
        let sgn = if exp < 0 { '-' } else { '+' };
        return format!("{sign}{m}e{sgn}{}", exp.abs());
    }
    let places = (p as i32 - 1 - exp).max(0) as usize;
    format!("{sign}{}", to_fixed(x.abs(), places))
}

fn grouped(x: f64) -> String {
    if !x.is_finite() {
        return number_text(x).to_string();
    }
    let s = to_fixed(x, 3);
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let (sign, int) = int.strip_prefix('-').map_or(("", int), |r| ("-", r));
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    let frac = frac.trim_end_matches('0');
    if frac.is_empty() {
        format!("{sign}{out}")
    } else {
        format!("{sign}{out}.{frac}")
    }
}

pub(super) fn number_method(n: f64, key: &str, args: &[Value]) -> Result<Value> {
    let arg = |i: usize| args.get(i).filter(|v| !matches!(v, Undefined));
    Ok(Str(match key {
        "toString" => match arg(0) {
            None => number_text(n).to_string(),
            Some(r) => {
                let r = r.number();
                if !(2. ..=36.).contains(&r) || r.fract() != 0. {
                    return Err("RangeError: toString() radix must be between 2 and 36".into());
                }
                if r == 10. {
                    number_text(n).to_string()
                } else {
                    radix_text(n, r as u32)
                }
            }
        },
        "toFixed" => {
            let p = arg(0).map_or(0., Value::number);
            if !(0. ..=100.).contains(&p) {
                return Err(
                    "RangeError: toFixed() digits argument must be between 0 and 100".into(),
                );
            }
            to_fixed(n, p as usize)
        }
        "toPrecision" => match arg(0) {
            None => number_text(n).to_string(),
            Some(p) => {
                let p = p.number();
                if !(1. ..=100.).contains(&p) {
                    return Err(
                        "RangeError: toPrecision() argument must be between 1 and 100".into(),
                    );
                }
                to_precision(n, p as usize)
            }
        },
        "toLocaleString" => grouped(n),
        "valueOf" => return Ok(Num(n)),
        _ => return Err(format!("TypeError: number.{key} is not a function")),
    }
    .into()))
}

pub(super) fn quote_single(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(q);
    for c in s.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            c if c == q => {
                out.push('\\');
                out.push(c)
            }
            c => out.push(c),
        }
    }
    out.push(q);
    out
}

pub(super) fn key_display(k: &str) -> String {
    let ident = k
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if ident || heap::index(k).is_some() {
        k.into()
    } else {
        quote_single(k)
    }
}

fn json_quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Json<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
}

impl Runtime {
    pub(super) fn call_builtin(
        &mut self,
        name: &'static str,
        args: &[Value],
        d: usize,
        receiver: Value,
    ) -> Result<Value> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Undefined);
        let num = |rt: &mut Self, i: usize| rt.numeric(arg(i));
        Ok(match name {
            "queueMicrotask" => {
                let cb = arg(0);
                if !cb.is_callable() {
                    return self.throw(
                        "TypeError",
                        "The \"callback\" argument must be of type function.",
                    );
                }
                self.enqueue(Job::Call(cb))?;
                Undefined
            }
            "setTimeout" | "setInterval" => {
                let callback = arg(0);
                if !callback.is_callable() {
                    return Err("Expected timer function".into());
                }
                if self.timers.len() >= 32 || args.len() > 2 {
                    return Err("Timer limit or extra arguments".into());
                }
                let delay =
                    (args.get(1).map_or(0., Value::number).max(0.) as u64).clamp(16, 86_400_000);
                self.next_id = self.next_id.checked_add(1).ok_or("Timer ID limit")?;
                self.timers.insert(
                    self.next_id,
                    Timer {
                        callback,
                        due: self.now.saturating_add(delay),
                        interval: (name == "setInterval").then_some(delay),
                    },
                );
                Num(self.next_id.into())
            }
            "clearTimeout" | "clearInterval" => {
                if let Some(id) = args.first() {
                    self.timers.remove(&(id.number() as u32));
                }
                Undefined
            }
            "Number" => match args.first() {
                Some(v) => Num(self.numeric(v.clone())?),
                None => Num(0.),
            },
            "String" => match args.first() {
                Some(v) => Str(self.stringify(v)?),
                None => Str("".into()),
            },
            "Boolean" => Bool(arg(0).truth()),
            "RegExp" => self.make_regexp(args)?,
            "Symbol" => return Err("Symbols are not supported".into()),
            "Function" => return Err("Dynamic code is not supported".into()),
            "Object" => match arg(0) {
                v @ Ref(_) => v,
                _ => self.record(None)?,
            },
            "Array" | "Array.of" => {
                if name == "Array" && args.len() == 1 && matches!(args[0], Num(_)) {
                    let n = args[0].number();
                    if n.fract() != 0. || !(0. ..=512.).contains(&n) {
                        return self.throw("RangeError", "Invalid array length");
                    }
                    return self.list(vec![Undefined; n as usize]);
                }
                self.list(args.to_vec())?
            }
            "Error" | "TypeError" | "RangeError" | "SyntaxError" | "ReferenceError" => {
                return self.construct_builtin(name, args, d);
            }
            "Event" | "Map" | "Set" | "Promise" => {
                return self.throw("TypeError", &format!("Constructor {name} requires 'new'"));
            }
            "parseInt" | "Number.parseInt" => {
                let s = self.stringify(&arg(0))?;
                let r = match arg(1) {
                    Undefined => None,
                    v => Some(self.numeric(v)?),
                };
                Num(parse_int(&s, r))
            }
            "parseFloat" | "Number.parseFloat" => {
                let s = self.stringify(&arg(0))?;
                Num(parse_float(&s))
            }
            "isNaN" => Bool(num(self, 0)?.is_nan()),
            "isFinite" => Bool(num(self, 0)?.is_finite()),
            "Number.isNaN" => Bool(matches!(arg(0), Num(n) if n.is_nan())),
            "Number.isFinite" => Bool(matches!(arg(0), Num(n) if n.is_finite())),
            "Number.isInteger" => {
                Bool(matches!(arg(0), Num(n) if n.is_finite() && n.fract() == 0.))
            }
            "Number.isSafeInteger" => Bool(
                matches!(arg(0), Num(n) if n.is_finite() && n.fract() == 0. && n.abs() <= 9007199254740991.),
            ),
            "Math.random" => {
                // xorshift64*: deterministic per page, never cryptographic.
                let mut x = self.seed;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.seed = x;
                Num((x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64)
            }
            "Math.min" | "Math.max" => {
                let mut acc = if name == "Math.min" {
                    f64::INFINITY
                } else {
                    f64::NEG_INFINITY
                };
                for i in 0..args.len() {
                    let v = num(self, i)?;
                    if v.is_nan() {
                        acc = f64::NAN;
                    } else if !acc.is_nan() {
                        let pick = if name == "Math.min" {
                            v < acc || (v == 0. && acc == 0. && v.is_sign_negative())
                        } else {
                            v > acc || (v == 0. && acc == 0. && acc.is_sign_negative())
                        };
                        if pick {
                            acc = v
                        }
                    }
                }
                Num(acc)
            }
            "Math.hypot" => {
                let mut sum = 0.;
                for i in 0..args.len() {
                    let v = num(self, i)?;
                    sum += v * v;
                }
                Num(sum.sqrt())
            }
            "Math.pow" => Num(pow(num(self, 0)?, num(self, 1)?)),
            "Math.atan2" => Num(num(self, 0)?.atan2(num(self, 1)?)),
            n if n.starts_with("Math.") => {
                let x = num(self, 0)?;
                Num(match &n[5..] {
                    "abs" => x.abs(),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "round" => {
                        // Half rounds toward positive infinity.
                        let f = x.floor();
                        if x - f >= 0.5 { f + 1. } else { f }
                    }
                    "trunc" => x.trunc(),
                    "sign" => {
                        if x.is_nan() || x == 0. {
                            x
                        } else {
                            x.signum()
                        }
                    }
                    "sqrt" => x.sqrt(),
                    "cbrt" => x.cbrt(),
                    "sin" => x.sin(),
                    "cos" => x.cos(),
                    "tan" => x.tan(),
                    "atan" => x.atan(),
                    "asin" => x.asin(),
                    "acos" => x.acos(),
                    "log" => x.ln(),
                    "log2" => x.log2(),
                    "log10" => x.log10(),
                    "exp" => x.exp(),
                    "fround" => x as f32 as f64,
                    "clz32" => (super::int32(x) as u32).leading_zeros() as f64,
                    _ => return Err(format!("Unsupported {n}")),
                })
            }
            "Object.keys" | "Object.values" | "Object.entries" | "Object.getOwnPropertyNames" => {
                let v = arg(0);
                let Ref(id) = v else {
                    if let Str(s) = &v {
                        let chars: Vec<_> = s.chars().collect();
                        let mut out = vec![];
                        for (i, c) in chars.iter().enumerate() {
                            out.push(match name {
                                "Object.values" => Str(c.to_string().into()),
                                "Object.entries" => self.list(vec![
                                    Str(i.to_string().into()),
                                    Str(c.to_string().into()),
                                ])?,
                                _ => Str(i.to_string().into()),
                            });
                        }
                        return self.list(out);
                    }
                    if v.nullish() {
                        return self
                            .throw("TypeError", "Cannot convert undefined or null to object");
                    }
                    return self.list(vec![]);
                };
                let keys = self.enumerable(id)?;
                let mut out = vec![];
                for k in keys {
                    out.push(match name {
                        "Object.values" => self.property(&Ref(id), &k)?,
                        "Object.entries" => {
                            let x = self.property(&Ref(id), &k)?;
                            self.list(vec![Str(k), x])?
                        }
                        _ => Str(k),
                    });
                }
                self.list(out)?
            }
            "Object.assign" => {
                let target = arg(0);
                if !matches!(target, Ref(_)) {
                    return self.throw("TypeError", "Cannot convert undefined or null to object");
                }
                for src in args.iter().skip(1) {
                    if let Ref(id) = src {
                        let id = *id;
                        for k in self.enumerable(id)? {
                            let x = self.property(&Ref(id), &k)?;
                            self.set(target.clone(), &k, x)?;
                        }
                    }
                }
                target
            }
            "Object.create" => match arg(0) {
                Null => {
                    let o = self.record(None)?;
                    let Ref(id) = o else { unreachable!() };
                    self.assign(id, "\0nullproto", Bool(true))?;
                    o
                }
                Ref(id) => self.record(Some(id))?,
                _ => {
                    return self.throw(
                        "TypeError",
                        "Object prototype may only be an Object or null",
                    );
                }
            },
            "Object.getPrototypeOf" => match arg(0) {
                Ref(id) => match self.cell(id) {
                    Cell::Record { parent, .. } => parent.map_or(Null, Ref),
                    _ => Null,
                },
                _ => Null,
            },
            "Object.fromEntries" => {
                let entries = self.iterate(&arg(0))?;
                let obj = self.record(None)?;
                for e in entries {
                    let k = self.property(&e, "0")?;
                    let v = self.property(&e, "1")?;
                    let k = self.key_text(&k)?;
                    self.set(obj.clone(), &k, v)?;
                }
                obj
            }
            "Object.freeze" => return Err("Object.freeze is not supported".into()),
            "Object.is" => Bool(match (arg(0), arg(1)) {
                (Num(a), Num(b)) => {
                    (a.is_nan() && b.is_nan())
                        || (a == b && a.is_sign_negative() == b.is_sign_negative())
                }
                (a, b) => a.eq(&b, false),
            }),
            "Array.isArray" => {
                Bool(matches!(arg(0), Ref(i) if matches!(self.cell(i), Cell::List(_))))
            }
            "Array.from" => {
                let src = arg(0);
                let items = match &src {
                    Ref(id) if matches!(self.cell(*id), Cell::Record { .. }) => {
                        let len = self.lookup(*id, "length")?.number();
                        if !(0. ..=512.).contains(&len) {
                            return self.throw("RangeError", "Invalid array length");
                        }
                        let mut v = vec![];
                        for i in 0..len as usize {
                            v.push(self.lookup(*id, &i.to_string())?);
                        }
                        v
                    }
                    v if v.nullish() => {
                        return self.throw("TypeError", "undefined is not iterable");
                    }
                    v => self.iterate(v)?,
                };
                let f = arg(1);
                if f.is_callable() {
                    let mut out = vec![];
                    for (i, x) in items.into_iter().enumerate() {
                        out.push(self.invoke(f.clone(), &[x, Num(i as f64)], d + 1)?);
                    }
                    self.list(out)?
                } else {
                    self.list(items)?
                }
            }
            "Promise.resolve" | "Promise.reject" => {
                self.promise(name == "Promise.resolve", arg(0))?
            }
            "Promise.all" | "Promise.allSettled" | "Promise.race" | "Promise.any" => {
                return self.combine(name, &arg(0));
            }
            "\0finally" => {
                // Bound as (finally, callback, ok): run the callback, then
                // pass the value through or rethrow the reason.
                if receiver.is_callable() {
                    self.invoke(receiver, &[], d + 1)?;
                }
                let value = arg(1);
                if !arg(0).truth() {
                    let text = format!("Uncaught {}", self.describe(&value));
                    self.thrown = Some(value);
                    return Err(text);
                }
                value
            }
            "\0settle" => {
                let Ref(id) = receiver else {
                    return Err("Invalid promise".into());
                };
                self.resolve_once(id, arg(0).truth(), arg(1))?;
                Undefined
            }
            "\0step" => return self.combine_step(receiver, args),
            "console.log" => return self.method(Console, "log", args, d + 1),
            "\0resume" => {
                self.resume(receiver, arg(0).truth(), arg(1), d)?;
                Undefined
            }
            "JSON.stringify" => {
                let indent = match arg(2) {
                    Num(n) => " ".repeat(n.clamp(0., 10.) as usize),
                    Str(s) => s.chars().take(10).collect(),
                    _ => String::new(),
                };
                let mut out = String::new();
                let mut seen = vec![];
                if self.json(&arg(0), &indent, 0, &mut out, &mut seen)? {
                    Str(out.into())
                } else {
                    Undefined
                }
            }
            "JSON.parse" => {
                let s = self.stringify(&arg(0))?;
                let mut j = Json {
                    s: s.as_bytes(),
                    src: &s,
                    i: 0,
                };
                let v = self.json_value(&mut j, 0)?;
                j.ws();
                if j.i != j.s.len() {
                    return self.throw(
                        "SyntaxError",
                        &format!(
                            "Unexpected non-whitespace character after JSON at position {}",
                            j.i
                        ),
                    );
                }
                v
            }
            "String.fromCharCode" => {
                let mut units = vec![];
                for i in 0..args.len() {
                    units.push(super::int32(num(self, i)?) as u16);
                }
                Str(String::from_utf16_lossy(&units).into())
            }
            "String.fromCodePoint" => {
                let mut s = String::new();
                for i in 0..args.len() {
                    let n = num(self, i)?;
                    match char::from_u32(n as u32).filter(|_| n.fract() == 0. && n >= 0.) {
                        Some(c) => s.push(c),
                        None => {
                            return self.throw(
                                "RangeError",
                                &format!("Invalid code point {}", number_text(n)),
                            );
                        }
                    }
                }
                Str(s.into())
            }
            _ => return Err(format!("{name} is not supported")),
        })
    }
    pub(super) fn construct_builtin(
        &mut self,
        name: &'static str,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Undefined);
        match name {
            n if is_error(n) => {
                let proto = self.proto(n)?;
                let e = self.record(Some(proto))?;
                if !matches!(arg(0), Undefined) {
                    let m = self.stringify(&arg(0))?;
                    self.set(e.clone(), "message", Str(m))?;
                }
                Ok(e)
            }
            "Map" | "Set" => {
                let set = name == "Set";
                let m = Ref(self.alloc(Cell::Map {
                    set,
                    entries: vec![],
                })?);
                let Ref(id) = m else { unreachable!() };
                let init = arg(0);
                if !init.nullish() {
                    for item in self.iterate(&init)? {
                        if set {
                            self.map_method(id, "add", &[item], d)?;
                        } else {
                            let k = self.property(&item, "0")?;
                            let v = self.property(&item, "1")?;
                            self.map_method(id, "set", &[k, v], d)?;
                        }
                    }
                }
                Ok(m)
            }
            "Event" => {
                let kind = self.stringify(&arg(0))?;
                let e = self.record(None)?;
                self.set(e.clone(), "type", Str(kind))?;
                let (mut bubbles, mut cancelable) = (Bool(false), Bool(false));
                if let Ref(o) = arg(1) {
                    bubbles = Bool(self.lookup(o, "bubbles")?.truth());
                    cancelable = Bool(self.lookup(o, "cancelable")?.truth());
                }
                self.set(e.clone(), "bubbles", bubbles)?;
                self.set(e.clone(), "cancelable", cancelable)?;
                Ok(e)
            }
            "Promise" => {
                let executor = arg(0);
                if !executor.is_callable() {
                    return self.throw("TypeError", "Promise resolver is not a function");
                }
                let id = self.alloc(Cell::Promise {
                    result: None,
                    waiting: vec![],
                })?;
                let resolve = Bound(Rc::new((Builtin("\0settle"), Ref(id), vec![Bool(true)])));
                let reject = Bound(Rc::new((Builtin("\0settle"), Ref(id), vec![Bool(false)])));
                if let Err(e) = self.invoke(executor, &[resolve, reject.clone()], d + 1) {
                    if fatal(&e) {
                        return Err(e);
                    }
                    let v = match self.thrown.take() {
                        Some(v) => v,
                        None => self.internal_error(&e)?,
                    };
                    self.resolve_once(id, false, v)?;
                }
                Ok(Ref(id))
            }
            "Array" | "Object" => self.call_builtin(name, args, d, Undefined),
            "RegExp" => self.make_regexp(args),
            _ => self.throw("TypeError", &format!("{name} is not a constructor")),
        }
    }
    fn json(
        &mut self,
        v: &Value,
        indent: &str,
        level: usize,
        out: &mut String,
        seen: &mut Vec<usize>,
    ) -> Result<bool> {
        self.spend(1)?;
        if out.len() > STRING_LIMIT {
            return Err("String length limit".into());
        }
        match v {
            Null => out.push_str("null"),
            Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Num(n) if n.is_finite() => out.push_str(&number_text(*n)),
            Num(_) => out.push_str("null"),
            Str(s) => json_quote(s, out),
            Ref(id) => {
                let id = *id;
                if seen.contains(&id) {
                    return self.throw("TypeError", "Converting circular structure to JSON");
                }
                if seen.len() >= 32 {
                    return Err("JSON nesting limit".into());
                }
                let to_json = if matches!(self.cell(id), Cell::Record { .. }) {
                    self.lookup(id, "toJSON")?
                } else {
                    Undefined
                };
                if to_json.is_callable() {
                    let r = self.call_with(to_json, &[], 1, Ref(id))?;
                    return self.json(&r, indent, level, out, seen);
                }
                seen.push(id);
                let pad = |out: &mut String, n: usize| {
                    if !indent.is_empty() {
                        out.push('\n');
                        for _ in 0..n {
                            out.push_str(indent)
                        }
                    }
                };
                match self.cell(id).clone() {
                    Cell::List(items) => {
                        out.push('[');
                        for (i, x) in items.iter().enumerate() {
                            if i > 0 {
                                out.push(',')
                            }
                            pad(out, level + 1);
                            if !self.json(x, indent, level + 1, out, seen)? {
                                out.push_str("null");
                            }
                        }
                        if !items.is_empty() {
                            pad(out, level);
                        }
                        out.push(']');
                    }
                    Cell::Record { .. } => {
                        out.push('{');
                        let mut first = true;
                        for k in self.enumerable(id)? {
                            let x = self.property(&Ref(id), &k)?;
                            if matches!(x, Undefined | Fn(_) | Bound(_) | Builtin(_)) {
                                continue;
                            }
                            let mark = out.len();
                            if !first {
                                out.push(',')
                            }
                            pad(out, level + 1);
                            json_quote(&k, out);
                            out.push(':');
                            if !indent.is_empty() {
                                out.push(' ')
                            }
                            if self.json(&x, indent, level + 1, out, seen)? {
                                first = false;
                            } else {
                                out.truncate(mark);
                            }
                        }
                        if !first {
                            pad(out, level);
                        }
                        out.push('}');
                    }
                    _ => out.push_str("{}"),
                }
                seen.pop();
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
    fn json_value(&mut self, j: &mut Json<'_>, depth: usize) -> Result<Value> {
        self.spend(1)?;
        if depth > 32 {
            return Err("JSON nesting limit".into());
        }
        j.ws();
        let fail = |rt: &mut Self, j: &Json<'_>| -> Result<Value> {
            if j.i >= j.s.len() {
                rt.throw("SyntaxError", "Unexpected end of JSON input")
            } else {
                rt.throw(
                    "SyntaxError",
                    &format!("Unexpected token in JSON at position {}", j.i),
                )
            }
        };
        match j.s.get(j.i) {
            Some(b'{') => {
                j.i += 1;
                let obj = self.record(None)?;
                j.ws();
                if j.s.get(j.i) == Some(&b'}') {
                    j.i += 1;
                    return Ok(obj);
                }
                loop {
                    j.ws();
                    if j.s.get(j.i) != Some(&b'"') {
                        return fail(self, j);
                    }
                    let Some(k) = j.string() else {
                        return fail(self, j);
                    };
                    j.ws();
                    if j.s.get(j.i) != Some(&b':') {
                        return fail(self, j);
                    }
                    j.i += 1;
                    let v = self.json_value(j, depth + 1)?;
                    self.set(obj.clone(), &k, v)?;
                    j.ws();
                    match j.s.get(j.i) {
                        Some(b',') => j.i += 1,
                        Some(b'}') => {
                            j.i += 1;
                            return Ok(obj);
                        }
                        _ => return fail(self, j),
                    }
                }
            }
            Some(b'[') => {
                j.i += 1;
                let mut items = vec![];
                j.ws();
                if j.s.get(j.i) == Some(&b']') {
                    j.i += 1;
                    return self.list(items);
                }
                loop {
                    items.push(self.json_value(j, depth + 1)?);
                    j.ws();
                    match j.s.get(j.i) {
                        Some(b',') => j.i += 1,
                        Some(b']') => {
                            j.i += 1;
                            return self.list(items);
                        }
                        _ => return fail(self, j),
                    }
                }
            }
            Some(b'"') => match j.string() {
                Some(s) => Ok(Str(s)),
                None => fail(self, j),
            },
            Some(b't') if j.src[j.i..].starts_with("true") => {
                j.i += 4;
                Ok(Bool(true))
            }
            Some(b'f') if j.src[j.i..].starts_with("false") => {
                j.i += 5;
                Ok(Bool(false))
            }
            Some(b'n') if j.src[j.i..].starts_with("null") => {
                j.i += 4;
                Ok(Null)
            }
            Some(b'-' | b'0'..=b'9') => {
                let start = j.i;
                if j.s[j.i] == b'-' {
                    j.i += 1
                }
                let int_start = j.i;
                while j.i < j.s.len() && j.s[j.i].is_ascii_digit() {
                    j.i += 1
                }
                if j.i == int_start || (j.s[int_start] == b'0' && j.i - int_start > 1) {
                    return fail(self, j);
                }
                if j.s.get(j.i) == Some(&b'.') {
                    j.i += 1;
                    let f = j.i;
                    while j.i < j.s.len() && j.s[j.i].is_ascii_digit() {
                        j.i += 1
                    }
                    if f == j.i {
                        return fail(self, j);
                    }
                }
                if matches!(j.s.get(j.i), Some(b'e' | b'E')) {
                    j.i += 1;
                    if matches!(j.s.get(j.i), Some(b'+' | b'-')) {
                        j.i += 1
                    }
                    let f = j.i;
                    while j.i < j.s.len() && j.s[j.i].is_ascii_digit() {
                        j.i += 1
                    }
                    if f == j.i {
                        return fail(self, j);
                    }
                }
                Ok(Num(j.src[start..j.i].parse().unwrap_or(f64::NAN)))
            }
            _ => fail(self, j),
        }
    }
    pub(super) fn string_method(
        &mut self,
        s: &Text,
        key: &str,
        args: &[Value],
        d: usize,
    ) -> Result<Value> {
        let arg = |i: usize| args.get(i).cloned().unwrap_or(Undefined);
        if matches!(
            key,
            "match" | "matchAll" | "search" | "replace" | "replaceAll" | "split"
        ) {
            if let Some((id, re)) = self.as_regex(&arg(0)) {
                return self.string_regex(s, key, id, re, args, d);
            }
            if matches!(key, "match" | "matchAll" | "search") {
                let flags = if key == "matchAll" { "g" } else { "" };
                let src = match arg(0) {
                    Undefined => "(?:)".into(),
                    v => self.stringify(&v)?,
                };
                let re = match super::regex::Regex::new(&src, flags) {
                    Ok(re) => Rc::new(re),
                    Err(e) => return self.throw("SyntaxError", &e),
                };
                let Ref(id) = self.regexp(re.clone())? else {
                    unreachable!()
                };
                return self.string_regex(s, key, id, re, args, d);
            }
        }
        let units: Vec<u16> = s.encode_utf16().collect();
        let len = units.len() as f64;
        self.spend(units.len() / 16)?;
        // Relative index helper used by slice, at and substring.
        let rel = |v: f64| -> usize {
            if v.is_nan() {
                0
            } else if v < 0. {
                (len + v.trunc()).max(0.) as usize
            } else {
                v.trunc().min(len) as usize
            }
        };
        let from16 = |u: &[u16]| -> Value { Str(String::from_utf16_lossy(u).into()) };
        let find = |hay: &[u16], needle: &[u16], from: usize| -> Option<usize> {
            if needle.is_empty() {
                return Some(from.min(hay.len()));
            }
            (from..hay.len().saturating_sub(needle.len() - 1))
                .find(|&i| hay[i..].starts_with(needle))
        };
        let text_arg = |rt: &mut Self, i: usize| -> Result<Vec<u16>> {
            Ok(rt.stringify(&arg(i))?.encode_utf16().collect())
        };
        let limit = |n: usize| -> Result<()> {
            if n > STRING_LIMIT {
                Err("String length limit".into())
            } else {
                Ok(())
            }
        };
        Ok(match key {
            "toString" | "valueOf" => Str(s.clone()),
            "charAt" | "at" => {
                let i = self.numeric(arg(0))?;
                let i = if i.is_nan() { 0. } else { i.trunc() };
                let i = if key == "at" && i < 0. { len + i } else { i };
                if i < 0. || i >= len {
                    if key == "at" {
                        Undefined
                    } else {
                        Str("".into())
                    }
                } else {
                    from16(&units[i as usize..i as usize + 1])
                }
            }
            "charCodeAt" | "codePointAt" => {
                let i = self.numeric(arg(0))?;
                let i = if i.is_nan() { 0. } else { i.trunc() };
                if i < 0. || i >= len {
                    if key == "codePointAt" {
                        Undefined
                    } else {
                        Num(f64::NAN)
                    }
                } else {
                    let i = i as usize;
                    let u = units[i];
                    if key == "codePointAt"
                        && (0xD800..0xDC00).contains(&u)
                        && let Some(&lo) = units.get(i + 1)
                        && (0xDC00..0xE000).contains(&lo)
                    {
                        Num(
                            (0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(lo) - 0xDC00))
                                as f64,
                        )
                    } else {
                        Num(u.into())
                    }
                }
            }
            "indexOf" | "includes" | "lastIndexOf" | "startsWith" | "endsWith" => {
                let needle = text_arg(self, 0)?;
                let pos = match arg(1) {
                    Undefined => None,
                    v => Some(self.numeric(v)?),
                };
                match key {
                    "indexOf" | "includes" => {
                        let from = rel(pos.unwrap_or(0.).max(0.));
                        let r = find(&units, &needle, from);
                        if key == "includes" {
                            Bool(r.is_some())
                        } else {
                            Num(r.map_or(-1., |i| i as f64))
                        }
                    }
                    "lastIndexOf" => {
                        let from = pos
                            .filter(|p| !p.is_nan())
                            .map_or(units.len(), |p| rel(p.max(0.)));
                        let r = (0..=from.min(units.len().saturating_sub(needle.len())))
                            .rev()
                            .find(|&i| units[i..].starts_with(&needle));
                        Num(r.map_or(-1., |i| i as f64))
                    }
                    "startsWith" => {
                        let from = rel(pos.unwrap_or(0.).max(0.));
                        Bool(units[from..].starts_with(&needle))
                    }
                    _ => {
                        let end = pos.map_or(units.len(), |p| rel(p.max(0.)));
                        Bool(units[..end].ends_with(&needle))
                    }
                }
            }
            "slice" => {
                let a = rel(self.numeric(arg(0))?);
                let b = match arg(1) {
                    Undefined => units.len(),
                    v => rel(self.numeric(v)?),
                };
                from16(if a < b { &units[a..b] } else { &[] })
            }
            "substring" | "substr" => {
                let clamp = |v: f64| {
                    if v.is_nan() {
                        0
                    } else {
                        v.clamp(0., len) as usize
                    }
                };
                let a = self.numeric(arg(0))?;
                if key == "substr" {
                    let start = rel(a);
                    let n = match arg(1) {
                        Undefined => len,
                        v => self.numeric(v)?,
                    };
                    let end = (start + clamp(n)).min(units.len());
                    from16(&units[start..end.max(start)])
                } else {
                    let b = match arg(1) {
                        Undefined => units.len(),
                        v => clamp(self.numeric(v)?),
                    };
                    let a = clamp(a);
                    from16(&units[a.min(b)..a.max(b)])
                }
            }
            "toUpperCase" | "toLocaleUpperCase" => Str(s.to_uppercase().into()),
            "toLowerCase" | "toLocaleLowerCase" => Str(s.to_lowercase().into()),
            "trim" => Str(s.trim_matches(is_js_space).into()),
            "trimStart" | "trimLeft" => Str(s.trim_start_matches(is_js_space).into()),
            "trimEnd" | "trimRight" => Str(s.trim_end_matches(is_js_space).into()),
            "padStart" | "padEnd" => {
                let target = self.numeric(arg(0))?;
                let fill: Vec<u16> = match arg(1) {
                    Undefined => vec![b' ' as u16],
                    v => self.stringify(&v)?.encode_utf16().collect(),
                };
                if target.is_nan() || target <= len || fill.is_empty() {
                    return Ok(Str(s.clone()));
                }
                limit(target as usize)?;
                let need = target as usize - units.len();
                let pad: Vec<u16> = fill.iter().cycle().take(need).copied().collect();
                let all: Vec<u16> = if key == "padStart" {
                    pad.into_iter().chain(units.iter().copied()).collect()
                } else {
                    units.iter().copied().chain(pad).collect()
                };
                from16(&all)
            }
            "repeat" => {
                let n = self.numeric(arg(0))?;
                if n < 0. || n.is_infinite() {
                    return self.throw(
                        "RangeError",
                        &format!("Invalid count value: {}", number_text(n)),
                    );
                }
                let n = if n.is_nan() { 0 } else { n as usize };
                limit(s.len().saturating_mul(n))?;
                self.spend(n)?;
                Str(s.repeat(n).into())
            }
            "concat" => {
                let mut out = s.to_string();
                for a in args {
                    out.push_str(&self.stringify(a)?);
                    limit(out.len())?;
                }
                Str(out.into())
            }
            "split" => {
                let max = match arg(1) {
                    Undefined => u32::MAX as usize,
                    v => self.numeric(v)? as u32 as usize,
                };
                let parts: Vec<Value> = match arg(0) {
                    Undefined => vec![Str(s.clone())],
                    sep => {
                        let sep: Vec<u16> = self.stringify(&sep)?.encode_utf16().collect();
                        if sep.is_empty() {
                            units
                                .iter()
                                .map(|u| from16(std::slice::from_ref(u)))
                                .collect()
                        } else {
                            let mut out = vec![];
                            let mut start = 0;
                            let mut i = 0;
                            while i + sep.len() <= units.len() {
                                if units[i..].starts_with(&sep) {
                                    out.push(from16(&units[start..i]));
                                    i += sep.len();
                                    start = i;
                                } else {
                                    i += 1;
                                }
                            }
                            out.push(from16(&units[start..]));
                            out
                        }
                    }
                };
                if parts.len() > 512 && max > 512 {
                    return Err("Array size limit".into());
                }
                self.list(parts.into_iter().take(max).collect())?
            }
            "replace" | "replaceAll" => {
                let pat: Vec<u16> = text_arg(self, 0)?;
                let with = arg(1);
                let mut out: Vec<u16> = vec![];
                let mut i = 0;
                let mut done = false;
                while i <= units.len() {
                    if !done && units[i..].starts_with(&pat) {
                        let rep = if with.is_callable() {
                            let m = from16(&pat);
                            let r = self.invoke(
                                with.clone(),
                                &[m, Num(i as f64), Str(s.clone())],
                                d + 1,
                            )?;
                            self.stringify(&r)?
                        } else {
                            let w = self.stringify(&with)?;
                            let caps = [Some((i, i + pat.len()))];
                            String::from_utf16_lossy(&super::regexp::expand(&w, &caps, &[], &units))
                                .into()
                        };
                        out.extend(rep.encode_utf16());
                        limit(out.len())?;
                        if key == "replace" {
                            done = true;
                        }
                        if pat.is_empty() {
                            if let Some(&u) = units.get(i) {
                                out.push(u);
                            }
                            i += 1;
                        } else {
                            i += pat.len();
                        }
                        continue;
                    }
                    if let Some(&u) = units.get(i) {
                        out.push(u);
                    }
                    i += 1;
                }
                from16(&out)
            }
            "localeCompare" => {
                let other = self.stringify(&arg(0))?;
                Num(match s.as_ref().cmp(other.as_ref()) {
                    std::cmp::Ordering::Less => -1.,
                    std::cmp::Ordering::Equal => 0.,
                    std::cmp::Ordering::Greater => 1.,
                })
            }
            "normalize" => Str(s.clone()),
            _ => {
                return self.throw("TypeError", &format!("string.{key} is not a function"));
            }
        })
    }
}

fn is_js_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

impl Json<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1
        }
    }
    fn string(&mut self) -> Option<Text> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let c = self.src[self.i..].chars().next()?;
            self.i += c.len_utf8();
            match c {
                '"' => return Some(out.into()),
                '\\' => {
                    let e = self.src[self.i..].chars().next()?;
                    self.i += 1;
                    match e {
                        '"' | '\\' | '/' => out.push(e),
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'u' => {
                            let h = self.src.get(self.i..self.i + 4)?;
                            let mut unit = u32::from_str_radix(h, 16).ok()?;
                            self.i += 4;
                            if (0xD800..0xDC00).contains(&unit)
                                && self.src[self.i..].starts_with("\\u")
                                && let Some(lo) = self
                                    .src
                                    .get(self.i + 2..self.i + 6)
                                    .and_then(|h| u32::from_str_radix(h, 16).ok())
                                && (0xDC00..0xE000).contains(&lo)
                            {
                                self.i += 6;
                                unit = 0x10000 + ((unit - 0xD800) << 10) + (lo - 0xDC00);
                            }
                            out.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                        }
                        _ => return None,
                    }
                }
                c if (c as u32) < 0x20 => return None,
                c => out.push(c),
            }
            if out.len() > STRING_LIMIT {
                return None;
            }
        }
    }
}
