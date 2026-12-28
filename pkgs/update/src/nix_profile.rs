use crate::{Installation, Prompt, Result, discovery, nix, required, terminal};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::{CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub elements: BTreeMap<String, Element>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub active: bool,
    pub attr_path: Option<String>,
    pub original_url: Option<String>,
    pub url: Option<String>,
    pub store_paths: Vec<PathBuf>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl Element {
    pub fn source_description(&self) -> String {
        match self.original_url.as_deref() {
            Some(url) if local_flake(url) => {
                format!("Local flake {url} · version set by its package definition")
            }
            Some(url) => url.into(),
            None => "No recorded flake update source".into(),
        }
    }

    pub fn version(&self, id: &str) -> Option<String> {
        let attr = self
            .attr_path
            .as_deref()
            .and_then(|path| path.rsplit('.').next());
        self.store_paths
            .iter()
            .filter_map(|path| {
                let (name, version) = discovery::store_name(path)?;
                Some((name != id && Some(name) != attr, version?))
            })
            .min_by_key(|(different_name, version)| (*different_name, version.len()))
            .map(|(_, version)| version.into())
    }
}

fn local_flake(source: &str) -> bool {
    source.starts_with("path:") || source.starts_with("git+file:") || source.starts_with("file:")
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Generation {
    link: PathBuf,
    number: u32,
    store: PathBuf,
}

impl Generation {
    fn read(path: &Path) -> Result<Self> {
        let link = fs::read_link(path)?;
        let number = generation_number(path, &link)
            .ok_or("profile does not point to a numbered generation")?;
        let generation = path.with_file_name(link.file_name().ok_or("invalid generation link")?);
        if path.parent().unwrap().join(&link) != generation {
            return Err("profile generation is outside its profile directory".into());
        }
        let store = fs::read_link(generation)?;
        if !store.is_absolute() || !store.join("manifest.json").is_file() {
            return Err("profile generation has no readable Nix profile manifest".into());
        }
        Ok(Self {
            link,
            number,
            store,
        })
    }
}

fn generation_number(profile: &Path, link: &Path) -> Option<u32> {
    let name = profile.file_name()?.to_str()?;
    link.file_name()?
        .to_str()?
        .strip_prefix(name)?
        .strip_prefix('-')?
        .strip_suffix("-link")?
        .parse()
        .ok()
}

pub struct Profile {
    pub path: PathBuf,
    pub manifest: Manifest,
    generation: Option<Generation>,
}

fn read_profile(path: &Path) -> Result<Manifest> {
    let mut command = nix();
    let json = required(
        command
            .args(["profile", "list", "--json", "--profile"])
            .arg(path),
    )?;
    Ok(serde_json::from_str(&json)?)
}

fn profile_path(path: &Path) -> Option<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..8 {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        path = fs::canonicalize(parent).ok()?.join(path.file_name()?);
        let link = fs::read_link(&path).ok()?;
        if generation_number(&path, &link).is_some()
            || fs::canonicalize(&path)
                .ok()?
                .join("manifest.json")
                .is_file()
                && discovery::store_root(&link).is_some()
            || fs::canonicalize(&path).ok()?.join("manifest.nix").is_file()
                && discovery::store_root(&link).is_some()
        {
            return Some(path);
        }
        path = path.parent()?.join(link);
    }
    None
}

pub fn discover(explicit: &[PathBuf]) -> (Vec<Profile>, Vec<String>) {
    if !discovery::on_path("nix") {
        let warnings = if explicit.is_empty() {
            Vec::new()
        } else {
            vec!["nix is unavailable".into()]
        };
        return (Vec::new(), warnings);
    }

    let mut warnings = Vec::new();
    let candidates = if explicit.is_empty() {
        standard_profiles()
    } else {
        explicit.to_vec()
    };
    let mut seen = BTreeSet::new();
    let mut profiles = Vec::new();
    for path in candidates {
        let Some(profile) = profile_path(&path) else {
            if !explicit.is_empty() {
                warnings.push(format!(
                    "{} is not a discovered Nix user profile",
                    path.display()
                ));
            }
            continue;
        };
        // NIX_PROFILES can also contain system and root-owned profiles.
        if fs::symlink_metadata(&profile).is_ok_and(|meta| meta.uid() != unsafe { libc::geteuid() })
        {
            if !explicit.is_empty() {
                warnings.push(format!(
                    "{} is owned by a different user",
                    profile.display()
                ));
            }
            continue;
        }
        if !seen.insert(profile.clone()) {
            continue;
        }
        let generation = Generation::read(&profile).ok();
        match read_profile(&profile) {
            Ok(manifest) if Generation::read(&profile).ok() == generation => {
                profiles.push(Profile {
                    path: profile,
                    manifest,
                    generation,
                });
            }
            Ok(_) => warnings.push(format!(
                "{} changed during inventory; try again",
                profile.display()
            )),
            Err(error) => warnings.push(format!(
                "could not inventory {}: {error}",
                profile.display()
            )),
        }
    }
    (profiles, warnings)
}

fn standard_profiles() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let home = discovery::home();
    if let Some(home) = &home {
        candidates.push(home.join(".nix-profile"));
    }
    if let Some(state) = discovery::xdg("XDG_STATE_HOME", ".local/state") {
        candidates.push(state.join("nix/profile"));
        add_profiles(&state.join("nix/profiles"), &mut candidates);
    }
    if let Some(path) = env::var_os("NIX_USER_PROFILE_DIR") {
        add_profiles(Path::new(&path), &mut candidates);
    }
    if let Some(user) = discovery::user_name() {
        let state = env::var_os("NIX_STATE_DIR")
            .map_or_else(|| PathBuf::from("/nix/var/nix"), PathBuf::from);
        add_profiles(&state.join("profiles/per-user").join(user), &mut candidates);
    }
    if let Ok(profiles) = env::var("NIX_PROFILES") {
        candidates.extend(profiles.split_whitespace().map(PathBuf::from));
    }
    candidates
}

fn add_profiles(dir: &Path, candidates: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if fs::read_link(&path).is_ok_and(|link| generation_number(&path, &link).is_some()) {
            candidates.push(path);
        }
    }
}

struct TempDirectory(PathBuf);

impl TempDirectory {
    fn beside(profile: &Path) -> Result<Self> {
        let template = profile
            .parent()
            .ok_or("profile needs a parent directory")?
            .join(".update.XXXXXX");
        let mut template = CString::new(template.as_os_str().as_bytes())?.into_bytes_with_nul();
        // mkdtemp atomically creates a mode-0700 directory and updates the template in place.
        let result = unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) };
        if result.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let name = CStr::from_bytes_until_nul(&template)?.to_bytes().to_vec();
        Ok(Self(PathBuf::from(std::ffi::OsString::from_vec(name))))
    }
}

impl Drop for TempDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn gc_root(link: &Path, store_path: &Path) -> Result<()> {
    required(
        Command::new("nix-store")
            .arg("--realise")
            .arg("--add-root")
            .arg(link)
            .arg(store_path),
    )?;
    if fs::read_link(link)? != store_path {
        return Err("Nix did not create the expected generation root".into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Candidate {
    name: String,
    version: Option<String>,
    paths: Vec<PathBuf>,
}

fn check_candidate(source: &str, attr: &str, check_only: bool) -> Result<Candidate> {
    let installable = format!("{source}#{attr}");
    let mut command = nix();
    if check_only {
        command.args(["--option", "allow-import-from-derivation", "false"]);
    }
    let json = required(command.args([
        "eval",
        "--json",
        "--refresh",
        "--no-write-lock-file",
        "--apply",
        "p: { inherit (p) name; version = if p ? version && builtins.isString p.version then p.version else null; paths = if p ? outputs then map (o: p.${o}.outPath) p.outputs else [ p.outPath ]; }",
        "--",
        &installable,
    ]))?;
    let candidate: Candidate = serde_json::from_str(&json)?;
    if candidate.paths.is_empty() {
        return Err("candidate has no Nix outputs".into());
    }
    Ok(candidate)
}

pub fn update(
    item: &Installation,
    live: &Profile,
    check_only: bool,
    prompt: &mut Prompt<impl BufRead, impl Write>,
) -> Result<()> {
    let selected = &live.manifest.elements[&item.id];
    prompt.say(format!(
        "Update source: {}",
        terminal(&selected.source_description())
    ))?;
    let (Some(source), Some(attr), Some(_)) =
        (&selected.original_url, &selected.attr_path, &selected.url)
    else {
        return Ok(());
    };
    let base = live.generation.as_ref();
    if !check_only && base.is_none() {
        prompt.say(
            "This profile layout has no verifiable rollback generation. Use Nix to manage it.",
        )?;
        return Ok(());
    }
    if !check_only && live.manifest.version != 3 {
        return Err("this Nix profile manifest version is unsupported for activation".into());
    }
    if let Some(base) = base {
        ensure_current(live, base)?;
    }

    let candidate = check_candidate(source, attr, check_only)?;
    let checked_version = candidate
        .version
        .as_deref()
        .filter(|value| !value.is_empty())
        .or_else(|| discovery::split_derivation(&candidate.name).1);
    prompt.say(format!(
        "Installed: {} → Candidate: {}",
        terminal(item.version.as_deref().unwrap_or("version unknown")),
        terminal(checked_version.unwrap_or(&candidate.name))
    ))?;
    if check_only {
        if let Some(base) = base {
            ensure_current(live, base)?;
        }
        let includes_installed = !selected.store_paths.is_empty()
            && selected
                .store_paths
                .iter()
                .all(|path| candidate.paths.contains(path));
        if includes_installed {
            prompt.say("The candidate includes the currently installed Nix outputs.")?;
        } else {
            prompt.say("The candidate has different Nix outputs.")?;
        }
        return Ok(());
    }
    let base = base.ok_or("profile has no verifiable rollback generation")?;
    prompt.say("Building in a temporary Nix profile…")?;
    prompt.output.flush()?;

    let stage = TempDirectory::beside(&live.path)?;
    let staged_profile = stage.0.join("profile");
    gc_root(&stage.0.join("profile-1-link"), &base.store)?;
    symlink("profile-1-link", &staged_profile)?;
    let status = nix()
        .args(["profile", "upgrade", "--no-write-lock-file", "--profile"])
        .arg(&staged_profile)
        .arg("--")
        .arg(&item.id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(format!("Nix profile staging exited with {status}").into());
    }

    let staged = Generation::read(&staged_profile)?;
    let manifest = read_profile(&staged_profile)?;
    let updated = verify(&live.manifest, &manifest, &item.id, &candidate)?;
    ensure_current(live, base)?;
    if updated == selected {
        let definition = if local_flake(source) {
            " The local flake's package definition controls the available version."
        } else {
            " The recorded flake source has no different upgrade."
        };
        prompt.say(format!(
            "{} is unchanged.{definition}",
            terminal(&item.name)
        ))?;
        return Ok(());
    }

    let installed_version = updated.version(&item.id);
    let version = checked_version
        .or(installed_version.as_deref())
        .unwrap_or("version unknown");
    prompt.say(format!(
        "Staged {}  {version}",
        terminal(&item.id),
        version = terminal(version)
    ))?;
    prompt.say(format!(
        "Resolved source: {}",
        terminal(updated.url.as_deref().unwrap_or(source))
    ))?;
    if !prompt.confirm("Activate this Nix profile generation?")? {
        prompt.say("Cancelled.")?;
        return Ok(());
    }

    let number = activate(live, base, &staged, &stage)?;
    prompt.say(format!(
        "Installed {} {} in generation {number}.",
        terminal(&item.name),
        terminal(version)
    ))?;
    prompt.say(format!(
        "Previous generation: {}. Rollback switches the whole profile.",
        base.number
    ))?;
    prompt.say(format!(
        "  nix profile rollback --profile {} --to {}",
        shell_quote(&live.path),
        base.number
    ))?;
    Ok(())
}

fn ensure_current(profile: &Profile, base: &Generation) -> Result<()> {
    if !Generation::read(&profile.path).is_ok_and(|current| &current == base) {
        return Err("the live Nix profile changed since discovery; run update again".into());
    }
    Ok(())
}

fn verify<'a>(
    live: &Manifest,
    staged: &'a Manifest,
    id: &str,
    candidate: &Candidate,
) -> Result<&'a Element> {
    if live.version != staged.version || live.elements.len() != staged.elements.len() {
        return Err("staged profile layout differs from the original profile".into());
    }
    for (name, element) in &live.elements {
        if name != id && staged.elements.get(name) != Some(element) {
            return Err("staging changed an unselected Nix profile entry".into());
        }
    }

    let old = &live.elements[id];
    let new = staged
        .elements
        .get(id)
        .ok_or("staging removed the selected Nix profile entry")?;
    let mut expected = old.clone();
    expected.url = new.url.clone();
    expected.store_paths.clone_from(&new.store_paths);
    if *new != expected || new.url.is_none() {
        return Err("staged package identity, source, or settings changed unexpectedly".into());
    }
    if new.store_paths.is_empty()
        || new
            .store_paths
            .iter()
            .any(|path| !candidate.paths.contains(path) || !path.exists())
    {
        return Err("staged outputs do not match the checked candidate; run update again".into());
    }
    Ok(new)
}

fn lock_profile(path: &Path) -> Result<File> {
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    // Match Nix PathLocks. Nix may unlink a lock while another process waits on it.
    loop {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&lock_path)?;
        file.lock()?;
        let locked = file.metadata()?;
        if let Ok(current) = fs::symlink_metadata(&lock_path)
            && locked.nlink() != 0
            && current.ino() == locked.ino()
            && current.dev() == locked.dev()
        {
            if !locked.is_file() || locked.len() != 0 {
                return Err("unexpected Nix lock file format".into());
            }
            return Ok(file);
        }
    }
}

fn activate(
    live: &Profile,
    base: &Generation,
    staged: &Generation,
    temp: &TempDirectory,
) -> Result<u32> {
    let _lock = lock_profile(&live.path)?;
    ensure_current(live, base)?;
    let parent = live.path.parent().unwrap();
    let highest = fs::read_dir(parent)?
        .map(|entry| entry.map(|entry| generation_number(&live.path, &entry.path())))
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .max()
        .ok_or("no current profile generations")?;
    let number = highest
        .checked_add(1)
        .ok_or("Nix profile generation number overflow")?;
    let name = live
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("profile name must be UTF-8")?;
    let generation_name = format!("{name}-{number}-link");
    let generation_link = parent.join(&generation_name);
    let next = temp.0.join("activate");
    symlink(&generation_name, &next)?;
    if fs::symlink_metadata(&generation_link).is_ok() {
        return Err("target generation already exists".into());
    }

    let activation = gc_root(&generation_link, &staged.store)
        .and_then(|_| ensure_current(live, base))
        .and_then(|_| Ok(fs::rename(next, &live.path)?));
    if let Err(error) = activation {
        if fs::read_link(&generation_link).is_ok_and(|target| target == staged.store)
            && let Err(cleanup) = fs::remove_file(&generation_link)
        {
            return Err(format!(
                "{error}; could not remove {}: {cleanup}",
                generation_link.display()
            )
            .into());
        }
        return Err(error);
    }
    Ok(number)
}

fn shell_quote(path: &Path) -> String {
    format!(
        "'{}'",
        terminal(&path.to_string_lossy()).replace('\'', "'\\''")
    )
}
