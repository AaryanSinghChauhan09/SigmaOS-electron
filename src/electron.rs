//! Electron domain model: `package.json` electron fields and the
//! Electron↔Chrome/Node version matrix.
//!
//! Faithful to Electron packaging: `main` entry, `devDependencies.
//! electron` version spec, `build` (electron-builder) config keys,
//! and the well-known Electron release → Chromium/Node mapping used
//! for compatibility checks.
#![forbid(unsafe_code)]
use std::collections::BTreeMap;

/// Parsed subset of package.json relevant to Electron.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ElectronManifest {
    /// `main` entry point (default index.js).
    pub main: Option<String>,
    /// `name`/`version`/`description` passthrough.
    pub name: Option<String>,
    pub version: Option<String>,
    /// `devDependencies.electron` spec (e.g. "^28.0.0").
    pub electron_spec: Option<String>,
    /// `dependencies` keys.
    pub dependencies: Vec<String>,
    /// `build` object keys (electron-builder config).
    pub build_keys: Vec<String>,
    /// `scripts` keys.
    pub scripts: Vec<String>,
}

/// Minimal JSON value for extraction.
#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<J>),
    Obj(BTreeMap<String, J>),
}

/// Very small JSON parser sufficient for package.json.
pub fn parse_json(text: &str) -> Option<J> {
    let b = text.as_bytes();
    let mut p = Parser { b, i: 0 };
    p.ws();
    let v = p.value()?;
    p.ws();
    Some(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }
    fn value(&mut self) -> Option<J> {
        self.ws();
        match self.peek()? {
            b'{' => self.obj(),
            b'[' => self.arr(),
            b'"' => self.string().map(J::Str),
            b't' => self.lit("true", J::Bool(true)),
            b'f' => self.lit("false", J::Bool(false)),
            b'n' => self.lit("null", J::Null),
            _ => self.num(),
        }
    }
    fn lit(&mut self, s: &str, v: J) -> Option<J> {
        if self.b[self.i..].starts_with(s.as_bytes()) {
            self.i += s.len();
            Some(v)
        } else {
            None
        }
    }
    fn num(&mut self) -> Option<J> {
        let start = self.i;
        while self.i < self.b.len()
            && matches!(
                self.b[self.i],
                b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E'
            )
        {
            self.i += 1;
        }
        std::str::from_utf8(&self.b[start..self.i])
            .ok()?
            .parse()
            .ok()
            .map(J::Num)
    }
    fn string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            match c {
                b'"' => return Some(out),
                b'\\' => {
                    let e = self.peek()?;
                    self.i += 1;
                    match e {
                        b'n' => out.push('\n'),
                        b't' => out.push('\t'),
                        b'r' => out.push('\r'),
                        b'u' => {
                            let hex = std::str::from_utf8(self.b.get(self.i..self.i + 4)?).ok()?;
                            let cp = u32::from_str_radix(hex, 16).ok()?;
                            self.i += 4;
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        other => out.push(other as char),
                    }
                }
                _ => out.push(c as char),
            }
        }
        None
    }
    fn obj(&mut self) -> Option<J> {
        self.i += 1; // {
        let mut map = BTreeMap::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Some(J::Obj(map));
        }
        loop {
            self.ws();
            let k = self.string()?;
            self.ws();
            if self.peek()? != b':' {
                return None;
            }
            self.i += 1;
            let v = self.value()?;
            map.insert(k, v);
            self.ws();
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(J::Obj(map));
                }
                _ => return None,
            }
        }
    }
    fn arr(&mut self) -> Option<J> {
        self.i += 1; // [
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Some(J::Arr(items));
        }
        loop {
            items.push(self.value()?);
            self.ws();
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(J::Arr(items));
                }
                _ => return None,
            }
        }
    }
}

fn obj_get<'a>(j: &'a J, key: &str) -> Option<&'a J> {
    if let J::Obj(m) = j {
        m.get(key)
    } else {
        None
    }
}

fn as_str(j: &J) -> Option<&str> {
    if let J::Str(s) = j {
        Some(s)
    } else {
        None
    }
}

/// Extract the Electron-relevant manifest fields.
pub fn manifest(json_text: &str) -> Option<ElectronManifest> {
    let j = parse_json(json_text)?;
    let name = obj_get(&j, "name").and_then(as_str).map(str::to_string);
    let version = obj_get(&j, "version").and_then(as_str).map(str::to_string);
    let main = obj_get(&j, "main").and_then(as_str).map(str::to_string);
    let electron_spec = obj_get(&j, "devDependencies")
        .and_then(|d| obj_get(d, "electron"))
        .and_then(as_str)
        .map(str::to_string);
    let dependencies = match obj_get(&j, "dependencies") {
        Some(J::Obj(deps)) => deps.keys().cloned().collect(),
        _ => Vec::new(),
    };
    let build_keys = match obj_get(&j, "build") {
        Some(J::Obj(build)) => build.keys().cloned().collect(),
        _ => Vec::new(),
    };
    let scripts = match obj_get(&j, "scripts") {
        Some(J::Obj(s)) => s.keys().cloned().collect(),
        _ => Vec::new(),
    };
    Some(ElectronManifest {
        main,
        name,
        version,
        electron_spec,
        dependencies,
        build_keys,
        scripts,
    })
}

/// Electron version → bundled Chromium major + Node major.
/// Table covers Electron 22–33 (LTS-ish releases).
pub fn electron_runtime(version: &str) -> Option<(u32, u32)> {
    let major: u32 = version
        .trim_start_matches('^')
        .trim_start_matches('~')
        .split(['.', '-'])
        .next()?
        .parse()
        .ok()?;
    // (electron_major) -> (chrome_major, node_major)
    let table: &[(u32, u32, u32)] = &[
        (22, 108, 16),
        (23, 110, 18),
        (24, 112, 18),
        (25, 114, 18),
        (26, 116, 18),
        (27, 118, 18),
        (28, 120, 18),
        (29, 122, 20),
        (30, 124, 20),
        (31, 126, 20),
        (32, 128, 20),
        (33, 130, 20),
    ];
    table
        .iter()
        .find(|(e, _, _)| *e == major)
        .map(|(_, c, n)| (*c, *n))
}

/// Resolve an Electron semver spec to a concrete major if possible
/// (exact, ^, ~, >=). Returns None for wildcards/ranges.
pub fn resolve_spec(spec: &str) -> Option<u32> {
    let s = spec.trim();
    for prefix in ["^", "~", ">=", ">"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            return rest.split(['.', '-']).next()?.parse().ok();
        }
    }
    if s.contains('*') || s.contains("||") || s.contains(' ') {
        return None;
    }
    s.split(['.', '-']).next()?.parse().ok()
}

/// Is this manifest plausibly an Electron app? (has electron dep or
/// electron-builder build config)
pub fn is_electron_app(m: &ElectronManifest) -> bool {
    m.electron_spec.is_some()
        || m.build_keys.iter().any(|k| {
            matches!(
                k.as_str(),
                "appId" | "productName" | "electronVersion" | "electronDownload"
            )
        })
}

/// Recommended `electron` devDependency spec for a target major.
pub fn spec_for(major: u32) -> String {
    format!("^{major}.0.0")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PKG: &str = r#"{
        "name": "my-app",
        "version": "1.2.3",
        "main": "dist/main.js",
        "devDependencies": { "electron": "^28.0.0", "vite": "^5.0.0" },
        "dependencies": { "react": "^18.0.0" },
        "build": { "appId": "com.example.app", "productName": "MyApp" },
        "scripts": { "start": "electron .", "build": "vite build" }
    }"#;

    #[test]
    fn parses_manifest() {
        let m = manifest(PKG).unwrap();
        assert_eq!(m.name.as_deref(), Some("my-app"));
        assert_eq!(m.main.as_deref(), Some("dist/main.js"));
        assert_eq!(m.electron_spec.as_deref(), Some("^28.0.0"));
        assert!(m.dependencies.contains(&"react".to_string()));
        assert!(m.build_keys.contains(&"appId".to_string()));
        assert!(is_electron_app(&m));
    }

    #[test]
    fn runtime_table() {
        assert_eq!(electron_runtime("28.0.0"), Some((120, 18)));
        assert_eq!(electron_runtime("^33.2.1"), Some((130, 20)));
        assert_eq!(electron_runtime("99.0.0"), None);
    }

    #[test]
    fn spec_resolution() {
        assert_eq!(resolve_spec("^28.0.0"), Some(28));
        assert_eq!(resolve_spec("~27.1.0"), Some(27));
        assert_eq!(resolve_spec("28"), Some(28));
        assert_eq!(resolve_spec(">=26 <29"), None);
        assert_eq!(spec_for(30), "^30.0.0");
    }

    #[test]
    fn json_strings_and_escapes() {
        let j = parse_json(r#"{"a":"x\ny\"z","b":[1,2.5,true,null]}"#).unwrap();
        assert_eq!(obj_get(&j, "a").and_then(as_str), Some("x\ny\"z"));
    }
}
