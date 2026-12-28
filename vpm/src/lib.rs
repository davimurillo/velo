//! VPM — VELO Package Manager foundation (VELO-SPEC-009).
//!
//! Provides strict `velo.toml` manifest parsing, SemVer validation, project scaffolding
//! (`velo new` / `velo init`), and FIPS 180-4 SHA-256 package integrity hashing.

pub mod sha256;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Strict SemVer version (`MAJOR.MINOR.PATCH`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(s: &str) -> Result<Self, ManifestError> {
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() != 3 {
            return Err(ManifestError::InvalidVersion(s.to_string()));
        }
        let major = parts[0]
            .parse::<u64>()
            .map_err(|_| ManifestError::InvalidVersion(s.to_string()))?;
        let minor = parts[1]
            .parse::<u64>()
            .map_err(|_| ManifestError::InvalidVersion(s.to_string()))?;
        let patch = parts[2]
            .parse::<u64>()
            .map_err(|_| ManifestError::InvalidVersion(s.to_string()))?;
        Ok(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Errors encountered while reading, validating, or scaffolding `velo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Io(String),
    Syntax { line: usize, message: String },
    MissingField(&'static str),
    InvalidPackageName(String),
    InvalidVersion(String),
    InvalidProfile(String),
    InvalidTarget(String),
    UnsafeEntryPath(String),
    AlreadyExists(String),
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Syntax { line, message } => write!(f, "velo.toml:{line}: {message}"),
            Self::MissingField(field) => write!(f, "velo.toml missing required field `{field}`"),
            Self::InvalidPackageName(n) => write!(
                f,
                "invalid package name `{n}` (must match `[a-z][a-z0-9_-]*`, length 1..=64)"
            ),
            Self::InvalidVersion(v) => {
                write!(f, "invalid SemVer version `{v}` (expected MAJOR.MINOR.PATCH)")
            }
            Self::InvalidProfile(p) => {
                write!(f, "invalid profile `{p}` (expected `easy`, `pro`, or `systems`)")
            }
            Self::InvalidTarget(t) => {
                write!(f, "invalid target `{t}` (expected `wasm32-wasi` or `native`)")
            }
            Self::UnsafeEntryPath(p) => {
                write!(f, "unsafe entry path `{p}` (must be relative within project)")
            }
            Self::AlreadyExists(p) => write!(f, "destination already exists: `{p}`"),
        }
    }
}

/// Validated `velo.toml` project manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeloManifest {
    pub name: String,
    pub version: SemVer,
    pub edition: String,
    pub profile: String,
    pub target: String,
    pub entry: String,
    pub deny_unused_result: bool,
    pub deny_warnings: bool,
    pub dependencies: BTreeMap<String, SemVer>,
}

impl VeloManifest {
    pub fn new_default(name: impl Into<String>) -> Result<Self, ManifestError> {
        let name = name.into();
        validate_package_name(&name)?;
        Ok(Self {
            name,
            version: SemVer {
                major: 0,
                minor: 1,
                patch: 0,
            },
            edition: "2026".to_string(),
            profile: "easy".to_string(),
            target: "wasm32-wasi".to_string(),
            entry: "src/main.velo".to_string(),
            deny_unused_result: false,
            deny_warnings: false,
            dependencies: BTreeMap::new(),
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, ManifestError> {
        let text = fs::read_to_string(path).map_err(|e| ManifestError::Io(e.to_string()))?;
        Self::parse(&text)
    }

    /// Parses and strictly validates a `velo.toml` document.
    pub fn parse(input: &str) -> Result<Self, ManifestError> {
        let mut section = String::new();
        let mut name: Option<String> = None;
        let mut version: Option<SemVer> = None;
        let mut edition = "2026".to_string();
        let mut profile = "easy".to_string();
        let mut target = "wasm32-wasi".to_string();
        let mut entry = "src/main.velo".to_string();
        let mut deny_unused_result = false;
        let mut deny_warnings = false;
        let mut dependencies = BTreeMap::new();

        for (idx, raw_line) in input.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_string();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                return Err(ManifestError::Syntax {
                    line: line_no,
                    message: format!("expected `key = value`, found `{line}`"),
                });
            };
            let key = k.trim();
            let val = v.trim();

            match (section.as_str(), key) {
                ("package", "name") => {
                    let s = parse_toml_string(val, line_no)?;
                    validate_package_name(&s)?;
                    name = Some(s);
                }
                ("package", "version") => {
                    let s = parse_toml_string(val, line_no)?;
                    version = Some(SemVer::parse(&s)?);
                }
                ("package", "edition") => {
                    edition = parse_toml_string(val, line_no)?;
                }
                ("package", "profile") => {
                    let p = parse_toml_string(val, line_no)?;
                    if !matches!(p.as_str(), "easy" | "pro" | "systems") {
                        return Err(ManifestError::InvalidProfile(p));
                    }
                    profile = p;
                }
                ("build", "target") => {
                    let t = parse_toml_string(val, line_no)?;
                    if !matches!(t.as_str(), "wasm32-wasi" | "native") {
                        return Err(ManifestError::InvalidTarget(t));
                    }
                    target = t;
                }
                ("build", "entry") => {
                    let e = parse_toml_string(val, line_no)?;
                    validate_safe_relative_path(&e)?;
                    entry = e;
                }
                ("diagnostics", "deny_unused_result") => {
                    deny_unused_result = parse_toml_bool(val, line_no)?;
                }
                ("diagnostics", "deny_warnings") => {
                    deny_warnings = parse_toml_bool(val, line_no)?;
                }
                ("dependencies", dep_name) => {
                    validate_package_name(dep_name)?;
                    let ver_str = parse_toml_string(val, line_no)?;
                    dependencies.insert(dep_name.to_string(), SemVer::parse(&ver_str)?);
                }
                _ => {
                    return Err(ManifestError::Syntax {
                        line: line_no,
                        message: format!("unknown manifest key `{section}.{key}`"),
                    });
                }
            }
        }

        Ok(Self {
            name: name.ok_or(ManifestError::MissingField("package.name"))?,
            version: version.ok_or(ManifestError::MissingField("package.version"))?,
            edition,
            profile,
            target,
            entry,
            deny_unused_result,
            deny_warnings,
            dependencies,
        })
    }

    /// Serializes the manifest in canonical `velo.toml` format.
    pub fn to_toml(&self) -> String {
        let mut out = format!(
            "[package]\nname = \"{}\"\nversion = \"{}\"\nedition = \"{}\"\nprofile = \"{}\"\n\n\
             [build]\ntarget = \"{}\"\nentry = \"{}\"\n\n\
             [diagnostics]\ndeny_unused_result = {}\ndeny_warnings = {}\n\n\
             [dependencies]\n",
            self.name,
            self.version,
            self.edition,
            self.profile,
            self.target,
            self.entry,
            self.deny_unused_result,
            self.deny_warnings
        );
        for (dep, ver) in &self.dependencies {
            out.push_str(&format!("{dep} = \"{ver}\"\n"));
        }
        out
    }

    /// Computes a deterministic SHA-256 provenance digest of the canonical manifest.
    pub fn manifest_sha256(&self) -> String {
        sha256::sha256_hex(self.to_toml().as_bytes())
    }
}

/// Validates package name against `[a-z][a-z0-9_-]*` (1..=64 chars).
pub fn validate_package_name(name: &str) -> Result<(), ManifestError> {
    let bytes = name.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 64
        || !bytes[0].is_ascii_lowercase()
        || !bytes
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    {
        return Err(ManifestError::InvalidPackageName(name.to_string()));
    }
    Ok(())
}

fn validate_safe_relative_path(path_str: &str) -> Result<(), ManifestError> {
    let p = Path::new(path_str);
    if p.is_absolute() || path_str.is_empty() {
        return Err(ManifestError::UnsafeEntryPath(path_str.to_string()));
    }
    for comp in p.components() {
        if matches!(comp, Component::ParentDir | Component::RootDir | Component::Prefix(_)) {
            return Err(ManifestError::UnsafeEntryPath(path_str.to_string()));
        }
    }
    Ok(())
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_str {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
        } else if ch == '#' && !in_str {
            return &line[..i];
        }
    }
    line
}

fn parse_toml_string(val: &str, line: usize) -> Result<String, ManifestError> {
    if val.len() >= 2 && val.starts_with('"') && val.ends_with('"') {
        Ok(val[1..val.len() - 1].to_string())
    } else {
        Err(ManifestError::Syntax {
            line,
            message: format!("expected quoted string, found `{val}`"),
        })
    }
}

fn parse_toml_bool(val: &str, line: usize) -> Result<bool, ManifestError> {
    match val {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ManifestError::Syntax {
            line,
            message: format!("expected boolean (`true` or `false`), found `{val}`"),
        }),
    }
}

/// Scaffolds a new VELO project directory (`velo new <name>`).
pub fn scaffold_new_project(root: &Path, name: &str) -> Result<PathBuf, ManifestError> {
    let manifest = VeloManifest::new_default(name)?;
    if root.exists() {
        return Err(ManifestError::AlreadyExists(root.display().to_string()));
    }
    write_project_files(root, &manifest, true)?;
    Ok(root.to_path_buf())
}

/// Initializes a VELO project in an existing directory (`velo init`), preserving existing files.
pub fn init_existing_dir(root: &Path, name: &str) -> Result<VeloManifest, ManifestError> {
    let manifest = VeloManifest::new_default(name)?;
    write_project_files(root, &manifest, false)?;
    Ok(manifest)
}

fn write_project_files(
    root: &Path,
    manifest: &VeloManifest,
    create_dir: bool,
) -> Result<(), ManifestError> {
    if create_dir {
        fs::create_dir_all(root).map_err(|e| ManifestError::Io(e.to_string()))?;
    }
    let src_dir = root.join("src");
    let tests_dir = root.join("tests");
    fs::create_dir_all(&src_dir).map_err(|e| ManifestError::Io(e.to_string()))?;
    fs::create_dir_all(&tests_dir).map_err(|e| ManifestError::Io(e.to_string()))?;

    let toml_path = root.join("velo.toml");
    if !toml_path.exists() {
        fs::write(&toml_path, manifest.to_toml()).map_err(|e| ManifestError::Io(e.to_string()))?;
    }

    let main_path = src_dir.join("main.velo");
    if !main_path.exists() {
        let main_src = format!(
            "// {} — VELO Application\n\n\
             fn main() -> Result<Unit, Error> effects [io.stdout] {{\n    \
                 let message = \"Hello from {} (VELO)\"\n    \
                 print(message)\n    \
                 let total = 0.1 + 0.2\n    \
                 assert(total == 0.3)\n    \
                 return Ok(())\n\
             }}\n",
            manifest.name, manifest.name
        );
        fs::write(&main_path, main_src).map_err(|e| ManifestError::Io(e.to_string()))?;
    }

    let test_path = tests_dir.join("basic_test.velo");
    if !test_path.exists() {
        let test_src = "\
fn test_exact_decimal_addition() -> Unit {\n    \
    let a = 0.1\n    \
    let b = 0.2\n    \
    assert(a + b == 0.3)\n\
}\n\n\
fn test_bankers_rounding() -> Result<Unit, Error> {\n    \
    let rounded = 2.5.round(0, RoundingMode::HALF_EVEN).unwrap()\n    \
    assert(rounded == 2.0)\n    \
    return Ok(())\n\
}\n";
        fs::write(&test_path, test_src).map_err(|e| ManifestError::Io(e.to_string()))?;
    }

    let gitignore_path = root.join(".gitignore");
    if !gitignore_path.exists() {
        fs::write(&gitignore_path, "/target/\n*.wasm\n")
            .map_err(|e| ManifestError::Io(e.to_string()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_manifest_and_validates_strict_constraints() {
        let m = VeloManifest::new_default("ledger_core").unwrap();
        let toml = m.to_toml();
        let parsed = VeloManifest::parse(&toml).unwrap();
        assert_eq!(m, parsed);
        assert_eq!(parsed.manifest_sha256().len(), 64);

        // Reject invalid SemVer, invalid name, unsafe path traversal, invalid profile
        assert!(VeloManifest::parse("[package]\nname = \"BadName\"\nversion = \"0.1.0\"\n").is_err());
        assert!(VeloManifest::parse("[package]\nname = \"ok\"\nversion = \"1.0\"\n").is_err());
        assert!(VeloManifest::parse("[package]\nname = \"ok\"\nversion = \"0.1.0\"\nprofile = \"turbo\"\n").is_err());
        assert!(VeloManifest::parse("[package]\nname = \"ok\"\nversion = \"0.1.0\"\n[build]\nentry = \"../escape.velo\"\n").is_err());
    }
}
