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
    CyclicDependency(String),
    LockMismatch {
        package: String,
        expected: String,
        actual: String,
    },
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
            Self::CyclicDependency(chain) => {
                write!(f, "cyclic package dependency detected: {chain}")
            }
            Self::LockMismatch {
                package,
                expected,
                actual,
            } => write!(
                f,
                "velo.lock integrity mismatch for package `{package}`: expected sha256 {expected}, found {actual}"
            ),
        }
    }
}

/// Dependency specification inside `[dependencies]` (VELO-SPEC-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DependencySpec {
    Version(SemVer),
    Path(String),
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
    pub dependencies: BTreeMap<String, DependencySpec>,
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

    /// Walks up ancestor directories from `from` searching for a `velo.toml` project root.
    pub fn find_project_root(from: &Path) -> Option<(PathBuf, Self)> {
        let mut cur = if from.is_file() {
            from.parent()?.to_path_buf()
        } else {
            from.to_path_buf()
        };
        loop {
            let candidate = cur.join("velo.toml");
            if candidate.is_file()
                && let Ok(manifest) = Self::from_file(&candidate)
            {
                return Some((cur, manifest));
            }
            if !cur.pop() {
                return None;
            }
        }
    }

    /// Resolves local `path` dependencies relative to `project_root`.
    pub fn resolve_local_dep_roots(&self, project_root: &Path) -> BTreeMap<String, PathBuf> {
        let mut out = BTreeMap::new();
        for (name, spec) in &self.dependencies {
            if let DependencySpec::Path(rel) = spec {
                out.insert(name.clone(), project_root.join(rel));
            }
        }
        out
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
                    let spec = parse_dependency_spec(val, line_no)?;
                    dependencies.insert(dep_name.to_string(), spec);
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
        for (dep, spec) in &self.dependencies {
            match spec {
                DependencySpec::Version(ver) => out.push_str(&format!("{dep} = \"{ver}\"\n")),
                DependencySpec::Path(path) => {
                    out.push_str(&format!("{dep} = {{ path = \"{path}\" }}\n"));
                }
            }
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

fn parse_dependency_spec(val: &str, line: usize) -> Result<DependencySpec, ManifestError> {
    if val.starts_with('{') && val.ends_with('}') {
        let inner = val[1..val.len() - 1].trim();
        let Some((k, v)) = inner.split_once('=') else {
            return Err(ManifestError::Syntax {
                line,
                message: format!("expected `{{ path = \"...\" }}`, found `{val}`"),
            });
        };
        if k.trim() != "path" {
            return Err(ManifestError::Syntax {
                line,
                message: format!("unsupported dependency attribute `{}`", k.trim()),
            });
        }
        let path_str = parse_toml_string(v.trim(), line)?;
        if path_str.is_empty() || Path::new(&path_str).is_absolute() {
            return Err(ManifestError::UnsafeEntryPath(path_str));
        }
        Ok(DependencySpec::Path(path_str))
    } else {
        let ver_str = parse_toml_string(val, line)?;
        Ok(DependencySpec::Version(SemVer::parse(&ver_str)?))
    }
}

/// Deterministic package lock entry recorded in `velo.lock` (VELO-SPEC-012).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedPackage {
    pub name: String,
    pub version: SemVer,
    pub source: String,
    pub sha256: String,
}

/// Reproducible lockfile (`velo.lock`) with FIPS 180-4 SHA-256 package integrity hashes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeloLockfile {
    pub lock_version: u32,
    pub packages: Vec<LockedPackage>,
}

impl VeloLockfile {
    /// Generates a deterministic lockfile by walking `project_root` and all local `path` dependencies.
    pub fn generate(project_root: &Path) -> Result<Self, ManifestError> {
        let mut by_name: BTreeMap<String, LockedPackage> = BTreeMap::new();
        let mut stack: Vec<String> = Vec::new();
        collect_locked_packages(project_root, "root", &mut stack, &mut by_name)?;
        Ok(Self {
            lock_version: 1,
            packages: by_name.into_values().collect(),
        })
    }

    pub fn to_toml(&self) -> String {
        let mut out = format!(
            "# Automatically generated by VPM (VELO-SPEC-012) — do not edit manually.\nlock_version = {}\n",
            self.lock_version
        );
        for pkg in &self.packages {
            out.push_str(&format!(
                "\n[[package]]\nname = \"{}\"\nversion = \"{}\"\nsource = \"{}\"\nsha256 = \"{}\"\n",
                pkg.name, pkg.version, pkg.source, pkg.sha256
            ));
        }
        out
    }

    pub fn parse(input: &str) -> Result<Self, ManifestError> {
        let mut lock_version: Option<u32> = None;
        let mut packages = Vec::new();
        let mut in_pkg = false;
        let mut cur_name: Option<String> = None;
        let mut cur_ver: Option<SemVer> = None;
        let mut cur_src: Option<String> = None;
        let mut cur_sha: Option<String> = None;

        let flush = |packages: &mut Vec<LockedPackage>,
                     name: &mut Option<String>,
                     ver: &mut Option<SemVer>,
                     src: &mut Option<String>,
                     sha: &mut Option<String>|
         -> Result<(), ManifestError> {
            packages.push(LockedPackage {
                name: name.take().ok_or(ManifestError::MissingField("package.name"))?,
                version: ver
                    .take()
                    .ok_or(ManifestError::MissingField("package.version"))?,
                source: src
                    .take()
                    .ok_or(ManifestError::MissingField("package.source"))?,
                sha256: sha
                    .take()
                    .ok_or(ManifestError::MissingField("package.sha256"))?,
            });
            Ok(())
        };

        for (idx, raw) in input.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_toml_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[package]]" {
                if in_pkg {
                    flush(
                        &mut packages,
                        &mut cur_name,
                        &mut cur_ver,
                        &mut cur_src,
                        &mut cur_sha,
                    )?;
                }
                in_pkg = true;
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                return Err(ManifestError::Syntax {
                    line: line_no,
                    message: format!("expected `key = value` in velo.lock, found `{line}`"),
                });
            };
            let key = k.trim();
            let val = v.trim();
            if !in_pkg {
                if key == "lock_version" {
                    lock_version = Some(val.parse::<u32>().map_err(|_| ManifestError::Syntax {
                        line: line_no,
                        message: format!("invalid lock_version `{val}`"),
                    })?);
                } else {
                    return Err(ManifestError::Syntax {
                        line: line_no,
                        message: format!("unknown lockfile header key `{key}`"),
                    });
                }
            } else {
                match key {
                    "name" => cur_name = Some(parse_toml_string(val, line_no)?),
                    "version" => cur_ver = Some(SemVer::parse(&parse_toml_string(val, line_no)?)?),
                    "source" => cur_src = Some(parse_toml_string(val, line_no)?),
                    "sha256" => cur_sha = Some(parse_toml_string(val, line_no)?),
                    other => {
                        return Err(ManifestError::Syntax {
                            line: line_no,
                            message: format!("unknown package key `{other}` in velo.lock"),
                        });
                    }
                }
            }
        }
        if in_pkg {
            flush(
                &mut packages,
                &mut cur_name,
                &mut cur_ver,
                &mut cur_src,
                &mut cur_sha,
            )?;
        }
        Ok(Self {
            lock_version: lock_version.ok_or(ManifestError::MissingField("lock_version"))?,
            packages,
        })
    }

    pub fn write_to(project_root: &Path) -> Result<Self, ManifestError> {
        let lock = Self::generate(project_root)?;
        fs::write(project_root.join("velo.lock"), lock.to_toml())
            .map_err(|e| ManifestError::Io(e.to_string()))?;
        Ok(lock)
    }

    pub fn verify(project_root: &Path) -> Result<(), ManifestError> {
        let lock_path = project_root.join("velo.lock");
        let text = fs::read_to_string(&lock_path).map_err(|e| ManifestError::Io(e.to_string()))?;
        let recorded = Self::parse(&text)?;
        let actual = Self::generate(project_root)?;
        let rec_map: BTreeMap<&str, &LockedPackage> = recorded
            .packages
            .iter()
            .map(|p| (p.name.as_str(), p))
            .collect();
        for pkg in &actual.packages {
            match rec_map.get(pkg.name.as_str()) {
                Some(rec) if rec.sha256 == pkg.sha256 && rec.version == pkg.version => {}
                Some(rec) => {
                    return Err(ManifestError::LockMismatch {
                        package: pkg.name.clone(),
                        expected: rec.sha256.clone(),
                        actual: pkg.sha256.clone(),
                    });
                }
                None => {
                    return Err(ManifestError::LockMismatch {
                        package: pkg.name.clone(),
                        expected: "<missing from velo.lock>".to_string(),
                        actual: pkg.sha256.clone(),
                    });
                }
            }
        }
        Ok(())
    }
}

fn collect_locked_packages(
    pkg_dir: &Path,
    source_label: &str,
    stack: &mut Vec<String>,
    out: &mut BTreeMap<String, LockedPackage>,
) -> Result<(), ManifestError> {
    let manifest = VeloManifest::from_file(&pkg_dir.join("velo.toml"))?;
    if stack.contains(&manifest.name) {
        let mut chain = stack.clone();
        chain.push(manifest.name);
        return Err(ManifestError::CyclicDependency(chain.join(" -> ")));
    }
    if out.contains_key(&manifest.name) {
        return Ok(());
    }
    stack.push(manifest.name.clone());

    let digest = hash_package_directory(pkg_dir)?;
    out.insert(
        manifest.name.clone(),
        LockedPackage {
            name: manifest.name.clone(),
            version: manifest.version,
            source: source_label.to_string(),
            sha256: digest,
        },
    );

    for (dep_name, spec) in &manifest.dependencies {
        match spec {
            DependencySpec::Path(rel) => {
                let dep_dir = pkg_dir.join(rel);
                collect_locked_packages(&dep_dir, &format!("path:{rel}"), stack, out)?;
            }
            DependencySpec::Version(ver) => {
                out.entry(dep_name.clone()).or_insert_with(|| LockedPackage {
                    name: dep_name.clone(),
                    version: *ver,
                    source: "registry".to_string(),
                    sha256: sha256::sha256_hex(format!("{dep_name}@{ver}").as_bytes()),
                });
            }
        }
    }

    stack.pop();
    Ok(())
}

/// Computes a deterministic SHA-256 digest over `velo.toml` and all sorted `.velo` files under `src/`.
pub fn hash_package_directory(pkg_dir: &Path) -> Result<String, ManifestError> {
    let mut files: Vec<PathBuf> = Vec::new();
    let toml = pkg_dir.join("velo.toml");
    if toml.is_file() {
        files.push(toml);
    }
    let src_dir = pkg_dir.join("src");
    if src_dir.is_dir() {
        collect_velo_files_sorted(&src_dir, &mut files)?;
    }
    files.sort();
    let mut buf = Vec::new();
    for path in files {
        let rel = path.strip_prefix(pkg_dir).unwrap_or(&path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        buf.extend_from_slice(rel_str.as_bytes());
        buf.push(0);
        let bytes = fs::read(&path).map_err(|e| ManifestError::Io(e.to_string()))?;
        buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        buf.extend_from_slice(&bytes);
        buf.push(0);
    }
    Ok(sha256::sha256_hex(&buf))
}

fn collect_velo_files_sorted(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), ManifestError> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| ManifestError::Io(e.to_string()))?
        .filter_map(|e| e.ok().map(|x| x.path()))
        .collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect_velo_files_sorted(&p, out)?;
        } else if p.extension().and_then(|e| e.to_str()) == Some("velo") {
            out.push(p);
        }
    }
    Ok(())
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

    #[test]
    fn parses_path_dependencies_and_verifies_lockfile_tampering() {
        let tmp = std::env::temp_dir().join(format!("velo_vpm_lock_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let lib_dir = tmp.join("tax_lib");
        let app_dir = tmp.join("app");
        fs::create_dir_all(lib_dir.join("src")).unwrap();
        fs::create_dir_all(app_dir.join("src")).unwrap();

        fs::write(
            lib_dir.join("velo.toml"),
            "[package]\nname = \"tax_lib\"\nversion = \"0.2.0\"\n[build]\nentry = \"src/lib.velo\"\n",
        )
        .unwrap();
        fs::write(
            lib_dir.join("src/lib.velo"),
            "pub fn rate() -> Decimal { return 0.18 }\n",
        )
        .unwrap();

        fs::write(
            app_dir.join("velo.toml"),
            "[package]\nname = \"app\"\nversion = \"0.2.0\"\n[dependencies]\ntax_lib = { path = \"../tax_lib\" }\n",
        )
        .unwrap();
        fs::write(
            app_dir.join("src/main.velo"),
            "fn main() -> Unit {}\n",
        )
        .unwrap();

        let lock = VeloLockfile::write_to(&app_dir).unwrap();
        assert_eq!(lock.packages.len(), 2);
        assert!(VeloLockfile::verify(&app_dir).is_ok());

        // Tampering with dependency source MUST fail lockfile SHA-256 verification
        fs::write(
            lib_dir.join("src/lib.velo"),
            "pub fn rate() -> Decimal { return 0.25 }\n",
        )
        .unwrap();
        let err = VeloLockfile::verify(&app_dir).unwrap_err();
        assert!(matches!(err, ManifestError::LockMismatch { ref package, .. } if package == "tax_lib"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
