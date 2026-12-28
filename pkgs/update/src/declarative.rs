use crate::{Installation, Owner, Prompt, Result, discovery, terminal};
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fmt;
use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Nixos,
    NixosUser,
    Home,
}

impl fmt::Display for Scope {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Nixos => "NixOS active system",
            Self::NixosUser => "NixOS active user environment",
            Self::Home => "Home Manager active generation",
        })
    }
}

pub fn discover(
    inventory: &mut Vec<Installation>,
    owned: &mut BTreeSet<PathBuf>,
    warnings: &mut Vec<String>,
) {
    let mut home_candidates = Vec::new();
    if let Some(state) = discovery::xdg("XDG_STATE_HOME", ".local/state") {
        home_candidates.push(state.join("home-manager/gcroots/current-home/home-path"));
        home_candidates.push(state.join("nix/profiles/home-manager/home-path"));
    }
    let mut user_profile = None;
    if let Some(user) = discovery::user_name() {
        home_candidates.push(
            Path::new("/nix/var/nix/profiles/per-user")
                .join(&user)
                .join("home-manager/home-path"),
        );
        user_profile = Some(Path::new("/etc/profiles/per-user").join(user));
    }

    let home = home_candidates
        .into_iter()
        .find_map(|path| path.canonicalize().ok());
    let mut environments = Vec::new();
    if let Some(home) = home {
        environments.push((Scope::Home, home));
    }
    if let Some(user_profile) = user_profile.and_then(|path| path.canonicalize().ok()) {
        environments.push((Scope::NixosUser, user_profile));
    }
    if let Ok(system) = fs::canonicalize("/run/current-system/sw") {
        environments.push((Scope::Nixos, system));
    }

    let environments_by_path: BTreeSet<_> =
        environments.iter().map(|(_, root)| root.clone()).collect();
    let mut home_outputs = BTreeSet::new();
    for (scope, root) in environments {
        let mut budget = 60_000;
        let mut outputs = BTreeSet::new();
        if let Some(store) = discovery::store_root(&root)
            && outputs_package_root(&store)
        {
            outputs.insert(store);
        } else {
            exported_outputs(&root, &mut outputs, &mut budget);
        }
        outputs.retain(|path| {
            !environments_by_path.contains(path) || path == &root && outputs_package_root(&root)
        });
        if budget == 0 {
            warnings.push(format!("{scope} scan reached its local entry limit"));
        }
        if scope == Scope::Home {
            home_outputs.clone_from(&outputs);
        }
        if scope == Scope::NixosUser {
            outputs.retain(|path| !home_outputs.contains(path));
        }
        owned.extend(outputs.iter().cloned());

        let mut packages: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for path in &outputs {
            if let Some((id, version)) = discovery::store_name(path) {
                let key = (id, version.map(primary_version));
                packages.entry(key).or_default().push(path.clone());
            }
        }
        for ((id, version), paths) in packages {
            let (mut name, names) = discovery::names_from_outputs(&paths);
            if name.is_empty() {
                name = discovery::display_name(id);
            }
            inventory.push(Installation {
                name,
                id: id.into(),
                version: version.map(str::to_owned),
                names,
                owner: Owner::Declarative(scope),
            });
        }
    }
}

fn outputs_package_root(path: &Path) -> bool {
    discovery::store_name(path).is_some_and(|(name, _)| {
        !matches!(
            name,
            "system-path" | "home-manager-path" | "user-environment"
        )
    })
}

fn primary_version(version: &str) -> &str {
    ["-bin", "-dev", "-doc", "-info", "-lib", "-man", "-terminfo"]
        .into_iter()
        .find_map(|suffix| version.strip_suffix(suffix))
        .unwrap_or(version)
}

fn exported_outputs(directory: &Path, outputs: &mut BTreeSet<PathBuf>, budget: &mut usize) {
    for entry in discovery::entries(directory) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink()
            && let Ok(target) = fs::read_link(&path)
        {
            let store = discovery::store_root(&target).or_else(|| {
                path.canonicalize()
                    .ok()
                    .and_then(|path| discovery::store_root(&path))
            });
            outputs.extend(store);
        } else if kind.is_dir() {
            exported_outputs(&path, outputs, budget);
        }
    }
}

pub fn explain(
    app: &Installation,
    scope: Scope,
    config: Option<&Path>,
    prompt: &mut Prompt<impl BufRead, impl Write>,
) -> Result<()> {
    prompt.say(format!("{} is managed by {scope}.", terminal(&app.name)))?;
    let repositories =
        config.map_or_else(|| configuration_roots(scope), |path| vec![path.to_owned()]);
    let mut locations = BTreeSet::new();
    for repo in &repositories {
        let mut budget = 5_000;
        find_declarations(repo, app, scope, &mut locations, &mut budget);
        if budget == 0 {
            prompt.say(format!(
                "Declaration scan reached its file limit in {}.",
                terminal(&repo.to_string_lossy())
            ))?;
        }
    }

    if locations.is_empty() {
        if repositories.is_empty() {
            prompt.say(
                "Configuration repository not found. Use --config DIR to locate declarations.",
            )?;
        } else {
            prompt.say("No direct package declaration found. Check the active configuration's modules, overlays, and inputs.")?;
        }
    } else {
        prompt.say("Possible declarations in the configuration source:")?;
        for (path, line) in locations {
            prompt.say(format!(
                "  {}:{line}",
                terminal(&path.display().to_string())
            ))?;
        }
    }

    prompt.say("Change the package declaration or its pinned input, then rebuild explicitly. A shared Nixpkgs input can change many packages.")?;
    match scope {
        Scope::Nixos | Scope::NixosUser => {
            prompt.say("Use nixos-rebuild with the active host configuration after reviewing the full change.")?;
        }
        Scope::Home => {
            prompt.say("Use home-manager switch for standalone configurations or nixos-rebuild when Home Manager is a NixOS module.")?;
        }
    }
    Ok(())
}

fn configuration_roots(scope: Scope) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Ok(current) = env::current_dir() {
        paths.extend(
            current
                .ancestors()
                .filter(|dir| {
                    [
                        "configuration.nix",
                        "nixos",
                        "hosts",
                        "home.nix",
                        "home-manager",
                    ]
                    .iter()
                    .any(|entry| dir.join(entry).exists())
                })
                .take(1)
                .map(Path::to_owned),
        );
    }
    if let Some(home) = discovery::home() {
        paths.push(home.join("nixos-config"));
    }
    if scope == Scope::Home
        && let Some(config) = discovery::xdg("XDG_CONFIG_HOME", ".config")
    {
        paths.push(config.join("home-manager"));
        paths.push(config.join("nixpkgs"));
    }
    paths.push(PathBuf::from("/etc/nixos"));
    paths
        .into_iter()
        .filter_map(|path| path.canonicalize().ok())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn find_declarations(
    directory: &Path,
    app: &Installation,
    scope: Scope,
    found: &mut BTreeSet<(PathBuf, usize)>,
    budget: &mut usize,
) {
    for entry in discovery::entries(directory) {
        if *budget == 0 {
            return;
        }
        *budget -= 1;
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if let Ok(kind) = entry.file_type() {
            if kind.is_dir() {
                find_declarations(&path, app, scope, found, budget);
            } else if kind.is_file()
                && path.extension().is_some_and(|name| name == "nix")
                && let Some(text) = discovery::small_file(&path, 512 * 1024)
            {
                for line in declaration_lines(&text, app, scope) {
                    found.insert((path.clone(), line));
                }
            }
        }
    }
}

fn declaration_lines(text: &str, app: &Installation, scope: Scope) -> BTreeSet<usize> {
    let mut lines = BTreeSet::new();
    let mut list_depth = 0_usize;
    let mut search_list = false;
    let mut assignment = false;
    let mut with_expression = false;
    let names = |word: &str| {
        let leaf = word.rsplit('.').next().unwrap_or(word);
        leaf == app.id
            || app.id.strip_suffix("-bin") == Some(leaf)
            || app.names.iter().any(|name| leaf == name)
    };
    for (token, line) in tokens(text) {
        if list_depth > 0 {
            match token {
                "[" => list_depth += 1,
                "]" => list_depth -= 1,
                token if names(token) => {
                    lines.insert(line);
                }
                _ => {}
            }
            continue;
        }
        if token == "=" && search_list {
            assignment = true;
        } else if assignment && token == "with" {
            with_expression = true;
        } else if with_expression && token == ";" {
            with_expression = false;
        } else if assignment && token == "[" {
            list_depth = 1;
            search_list = false;
            assignment = false;
            with_expression = false;
        } else if token == ";" {
            search_list = false;
            assignment = false;
        } else if !assignment {
            search_list = match scope {
                Scope::Home => token == "home.packages",
                Scope::Nixos => token == "environment.systemPackages",
                Scope::NixosUser => {
                    token.starts_with("users.users.") && token.ends_with(".packages")
                }
            };
            if let Some(program) = token
                .strip_prefix("programs.")
                .and_then(|token| token.strip_suffix(".enable"))
                && names(program)
            {
                lines.insert(line);
            }
        }
    }
    lines
}

fn tokens(text: &str) -> Vec<(&str, usize)> {
    let mut tokens = Vec::new();
    let mut remaining = text;
    let mut line = 1;
    while let Some(ch) = remaining.chars().next() {
        let parsed = if ch == '#' {
            remaining.find('\n').unwrap_or(remaining.len())
        } else if let Some(comment) = remaining.strip_prefix("/*") {
            comment.find("*/").map_or(remaining.len(), |end| end + 4)
        } else if let Some(body) = remaining.strip_prefix("''") {
            body.find("''").map_or(remaining.len(), |end| end + 4)
        } else if let Some(body) = remaining.strip_prefix('"') {
            let mut escaped = false;
            body.char_indices()
                .find_map(|(index, ch)| {
                    if ch == '"' && !escaped {
                        return Some(index + 2);
                    }
                    escaped = ch == '\\' && !escaped;
                    None
                })
                .unwrap_or(remaining.len())
        } else if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
            let end = remaining
                .find(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '_' | '-' | '.'))
                .unwrap_or(remaining.len());
            tokens.push((&remaining[..end], line));
            end
        } else {
            if matches!(ch, '=' | ';' | '[' | ']') {
                tokens.push((&remaining[..ch.len_utf8()], line));
            }
            ch.len_utf8()
        };
        let (parsed, rest) = remaining.split_at(parsed);
        line += parsed.bytes().filter(|&byte| byte == b'\n').count();
        remaining = rest;
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locates_package_lists_and_ignores_comments_and_other_scopes() {
        let app = Installation {
            name: "Fixture App".into(),
            id: "fixture-app".into(),
            version: None,
            names: vec!["another-attribute".into()],
            owner: Owner::Declarative(Scope::Nixos),
        };
        let source = r#"
          # environment.systemPackages = [ fixture-app ];
          programs.example.text = "environment.systemPackages = [ fixture-app ];";
          home.packages = [ pkgs.fixture-app ];
          environment.systemPackages = with pkgs; [
            # fixture-app
            pkgs.another-attribute
            /* fixture-app */
          ];
        "#;
        assert_eq!(
            declaration_lines(source, &app, Scope::Nixos),
            BTreeSet::from([7])
        );
        assert_eq!(
            declaration_lines(source, &app, Scope::Home),
            BTreeSet::from([4])
        );
    }
}
