use crate::{Installation, Owner, declarative, flatpak, nix_profile};
use std::collections::BTreeSet;
use std::env;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

pub fn inventory(profiles: &[PathBuf]) -> (Vec<Installation>, Vec<String>) {
    let mut declarative_items = Vec::new();
    let mut declarative_warnings = Vec::new();
    let mut owned_paths = BTreeSet::new();
    let ((profiles, mut warnings), (flatpaks, flatpak_warnings)) = thread::scope(|scope| {
        scope.spawn(|| {
            declarative::discover(
                &mut declarative_items,
                &mut owned_paths,
                &mut declarative_warnings,
            );
        });
        // Keep the manager processes sequential while the generation scan runs.
        (nix_profile::discover(profiles), flatpak::discover())
    });

    let mut items = Vec::new();
    for profile in profiles {
        let profile = Arc::new(profile);
        for (id, element) in &profile.manifest.elements {
            let (mut name, mut names) = names_from_outputs(&element.store_paths);
            if let Some(attr) = element
                .attr_path
                .as_deref()
                .and_then(|path| path.rsplit('.').next())
            {
                names.push(attr.into());
            }
            if name.is_empty() {
                name = display_name(id);
            }
            if element.active {
                owned_paths.extend(element.store_paths.iter().cloned());
            }
            items.push(Installation {
                name,
                id: id.into(),
                version: element.version(id),
                names,
                owner: Owner::Nix(Arc::clone(&profile)),
            });
        }
    }

    let flatpak_ids: BTreeSet<_> = flatpaks.iter().map(|item| item.id.clone()).collect();
    items.extend(flatpaks);
    items.append(&mut declarative_items);
    warnings.extend(flatpak_warnings);
    warnings.append(&mut declarative_warnings);
    discover_unowned(&mut items, &owned_paths, &flatpak_ids);

    items.sort_by_cached_key(|item| {
        let order = match item.owner {
            Owner::Nix(_) => 0,
            Owner::Flatpak(_) => 1,
            Owner::Declarative(_) => 2,
            Owner::Unknown { .. } => 3,
        };
        (
            item.name.to_lowercase(),
            order,
            item.id.clone(),
            item.scope(),
        )
    });
    (items, warnings)
}

pub fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

pub fn user_name() -> Option<String> {
    // Use the effective UID, which determines which profile Nix opens.
    let uid = unsafe { libc::geteuid() };
    let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = vec![0_u8; 16 * 1024];
    let mut result = std::ptr::null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut result,
        )
    };
    if status != 0 || result.is_null() {
        return None;
    }
    unsafe { std::ffi::CStr::from_ptr((*result).pw_name) }
        .to_str()
        .ok()
        .map(str::to_owned)
}

pub fn xdg(variable: &str, fallback: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| home().map(|home| home.join(fallback)))
}

pub fn store_root(path: &Path) -> Option<PathBuf> {
    if path.starts_with("/nix/store") {
        return store_root_in(path, Path::new("/nix/store"));
    }
    let store = PathBuf::from(env::var_os("NIX_STORE_DIR")?);
    store_root_in(path, &store)
}

fn store_root_in(path: &Path, store: &Path) -> Option<PathBuf> {
    let name = path
        .strip_prefix(store)
        .ok()?
        .components()
        .next()?
        .as_os_str();
    valid_store_basename(name.to_str()?).then(|| store.join(name))
}

fn valid_store_basename(name: &str) -> bool {
    name.split_once('-').is_some_and(|(hash, tail)| {
        hash.len() == 32
            && !tail.is_empty()
            && hash
                .bytes()
                .all(|byte| b"0123456789abcdfghijklmnpqrsvwxyz".contains(&byte))
    })
}

pub fn store_name(path: &Path) -> Option<(&str, Option<&str>)> {
    let name = path.file_name()?.to_str()?;
    if !valid_store_basename(name) {
        return None;
    }
    Some(split_derivation(name.split_once('-')?.1))
}

pub fn split_derivation(name: &str) -> (&str, Option<&str>) {
    let split = name.match_indices('-').find_map(|(index, _)| {
        let next = name.as_bytes().get(index + 1)?;
        (!next.is_ascii_alphabetic()).then_some(index)
    });
    match split {
        Some(index) if index + 1 < name.len() => (&name[..index], Some(&name[index + 1..])),
        _ => (name, None),
    }
}

pub fn display_name(id: &str) -> String {
    id.trim_end_matches("-bin")
        .split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut characters = word.chars();
            let initial: String = characters
                .next()
                .into_iter()
                .flat_map(char::to_uppercase)
                .collect();
            initial + characters.as_str()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn small_file(path: &Path, limit: u64) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut data = String::new();
    File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_string(&mut data)
        .ok()?;
    (data.len() as u64 <= limit).then_some(data)
}

pub fn ini_value<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            in_section = header == section;
        } else if in_section
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim());
        }
    }
    None
}

fn exec_name(value: &str) -> Option<&str> {
    let command = if let Some(quoted) = value.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        value.split_whitespace().next()?
    };
    (!command.starts_with('%')).then_some(command)
}

struct Desktop {
    name: String,
    command: Option<String>,
    names: Vec<String>,
    visible: bool,
}

fn desktop(path: &Path) -> Option<Desktop> {
    let text = small_file(path, 128 * 1024)?;
    let value = |key| ini_value(&text, "Desktop Entry", key);
    if value("Type") != Some("Application") || value("Hidden") == Some("true") {
        return None;
    }
    let name = value("Name")?.replace("\\s", " ").replace("\\\\", "\\");
    let command = value("Exec").and_then(exec_name).map(str::to_owned);
    let mut names = Vec::new();
    if let Some(file) = path.file_stem().and_then(|name| name.to_str()) {
        names.push(file.into());
    }
    if let Some(command) = command
        .as_deref()
        .and_then(|command| Path::new(command).file_name()?.to_str())
    {
        names.push(command.into());
    }
    if let Some(class) = value("StartupWMClass").filter(|value| !value.is_empty()) {
        names.push(class.into());
    }
    Some(Desktop {
        name,
        command,
        names,
        visible: value("NoDisplay") != Some("true"),
    })
}

pub fn names_from_outputs(outputs: &[PathBuf]) -> (String, Vec<String>) {
    let mut name = String::new();
    let mut names = Vec::new();
    for output in outputs {
        for entry in entries(&output.join("bin")).chain(entries(&output.join("sbin"))) {
            if let Ok(name) = entry.file_name().into_string() {
                names.push(name);
            }
        }
        let mut files: Vec<_> = entries(&output.join("share/applications"))
            .map(|entry| entry.path())
            .filter(|file| {
                file.extension()
                    .is_some_and(|extension| extension == "desktop")
            })
            .collect();
        files.sort();
        for app in files.iter().filter_map(|file| desktop(file)) {
            if name.is_empty() && app.visible {
                name = app.name.clone();
            }
            names.push(app.name);
            names.extend(app.names);
        }
    }
    names.sort();
    names.dedup();
    (name, names)
}

pub fn entries(path: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(path).into_iter().flatten().flatten()
}

fn path_dirs() -> Vec<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .filter(|path| path.is_absolute())
        .collect()
}

fn executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

pub fn on_path(program: &str) -> bool {
    path_dirs()
        .into_iter()
        .any(|path| executable(&path.join(program)))
}

fn discover_unowned(
    items: &mut Vec<Installation>,
    owned: &BTreeSet<PathBuf>,
    flatpak_ids: &BTreeSet<String>,
) {
    let home = home();
    let paths = path_dirs();
    let mut tracked = BTreeSet::new();
    let is_owned = |path: &Path| store_root(path).is_some_and(|root| owned.contains(&root));
    let is_user = |path: &Path| home.as_ref().is_some_and(|home| path.starts_with(home));

    let mut data_directories = Vec::new();
    if let Some(data_home) = xdg("XDG_DATA_HOME", ".local/share") {
        data_directories.push(data_home);
    }
    let data_dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    data_directories.extend(env::split_paths(&data_dirs).filter(|path| path.is_absolute()));
    let mut visited = BTreeSet::new();
    for directory in data_directories {
        let Ok(directory) = fs::canonicalize(directory.join("applications")) else {
            continue;
        };
        if !visited.insert(directory.clone()) || is_owned(&directory) {
            continue;
        }
        for file in entries(&directory) {
            let path = file.path();
            let Some(id) = path.file_stem().and_then(|id| id.to_str()) else {
                continue;
            };
            if path.extension().is_none_or(|value| value != "desktop") || flatpak_ids.contains(id) {
                continue;
            }
            let Ok(target) = fs::canonicalize(&path) else {
                continue;
            };
            if is_owned(&target) || tracked.contains(&target) {
                continue;
            }
            let Some(app) = desktop(&path) else { continue };
            let program = app.command.as_deref().and_then(|command| {
                let command = Path::new(command);
                let found = if command.is_absolute() {
                    executable(command).then(|| command.to_path_buf())
                } else {
                    paths
                        .iter()
                        .map(|path| path.join(command))
                        .find(|path| executable(path))
                };
                found.and_then(|path| path.canonicalize().ok())
            });
            if program.as_ref().is_some_and(|program| is_owned(program)) {
                continue;
            }
            tracked.insert(target);
            tracked.extend(program);
            items.push(Installation {
                name: app.name,
                id: id.into(),
                version: None,
                names: app.names,
                owner: Owner::Unknown {
                    user: is_user(&path),
                    path,
                },
            });
        }
    }

    let mut visited = BTreeSet::new();
    for path in paths {
        let Ok(directory) = path.canonicalize() else {
            continue;
        };
        if is_owned(&directory) || !visited.insert(directory.clone()) {
            continue;
        }
        // Packages in Nix environments are inventoried through their profile or generation.
        if store_root(&directory).is_some() {
            continue;
        }
        for entry in entries(&directory) {
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            let target = entry.path();
            if !executable(&target) {
                continue;
            }
            let Ok(canonical) = target.canonicalize() else {
                continue;
            };
            if is_owned(&canonical) || !tracked.insert(canonical) {
                continue;
            }
            let command = path.join(&id);
            items.push(Installation {
                name: id.clone(),
                id,
                version: None,
                names: Vec::new(),
                owner: Owner::Unknown {
                    user: is_user(&command),
                    path: command,
                },
            });
        }
    }
}
