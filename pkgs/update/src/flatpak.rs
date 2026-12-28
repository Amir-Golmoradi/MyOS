use crate::{Installation, Owner, Prompt, Result, captured, discovery, required, terminal};
use serde::Deserialize;
use std::env;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Scope {
    User,
    System,
    Named(String),
}

impl Scope {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "user" => Some(Self::User),
            "system" => Some(Self::System),
            name => name
                .strip_prefix("system (")?
                .strip_suffix(')')
                .filter(|id| valid_component(id))
                .map(|id| Self::Named(id.into())),
        }
    }

    fn option(&self) -> String {
        match self {
            Self::User => "--user".into(),
            Self::System => "--system".into(),
            Self::Named(name) => format!("--installation={name}"),
        }
    }
}

pub struct App {
    scope: Scope,
    reference: String,
    pub origin: Option<String>,
    commit: Option<String>,
}

impl App {
    pub fn scope(&self) -> String {
        match &self.scope {
            Scope::User => "Flatpak user installation".into(),
            Scope::System => "Flatpak system installation".into(),
            Scope::Named(name) => format!("Flatpak system installation {name}"),
        }
    }

    pub fn arch_branch(&self) -> &str {
        self.reference.splitn(3, '/').nth(2).unwrap_or_default()
    }

    fn command(&self, action: &str) -> Command {
        let mut command = command(action);
        command.arg(self.scope.option());
        command
    }

    fn executable(&self) -> Option<String> {
        let base = match &self.scope {
            Scope::User => env::var_os("FLATPAK_USER_DIR")
                .map(PathBuf::from)
                .or_else(|| {
                    discovery::xdg("XDG_DATA_HOME", ".local/share").map(|dir| dir.join("flatpak"))
                }),
            Scope::System => Some(
                env::var_os("FLATPAK_SYSTEM_DIR")
                    .map_or_else(|| PathBuf::from("/var/lib/flatpak"), PathBuf::from),
            ),
            Scope::Named(name) => named_directory(name),
        }?;
        let text = discovery::small_file(
            &base.join(&self.reference).join("active/metadata"),
            128 * 1024,
        )?;
        discovery::ini_value(&text, "Application", "command").map(str::to_owned)
    }
}

fn named_directory(name: &str) -> Option<PathBuf> {
    let config = env::var_os("FLATPAK_CONFIG_DIR")
        .map_or_else(|| PathBuf::from("/etc/flatpak"), PathBuf::from);
    let section = format!("Installation \"{name}\"");
    discovery::entries(&config.join("installations.d"))
        .filter(|file| file.path().extension().is_some_and(|ext| ext == "conf"))
        .find_map(|file| {
            let config = discovery::small_file(&file.path(), 128 * 1024)?;
            let path = PathBuf::from(discovery::ini_value(&config, &section, "Path")?);
            path.is_absolute().then_some(path)
        })
}

fn command(action: &str) -> Command {
    let mut command = Command::new("flatpak");
    command.arg(action).env("LC_ALL", "C");
    command
}

#[derive(Deserialize)]
struct Row {
    name: String,
    #[serde(rename = "ref")]
    reference: String,
    version: Option<String>,
    origin: Option<String>,
    installation: String,
    #[serde(rename = "active_commit", alias = "active")]
    active: Option<String>,
}

fn valid_component(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with(['-', '.'])
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'.' | b'-' | b'_'))
}

fn parse_row(row: Row) -> Result<Installation> {
    let scope = Scope::parse(&row.installation).ok_or("unrecognized Flatpak installation scope")?;
    let reference = row.reference.strip_prefix("app/").unwrap_or(&row.reference);
    let components: Vec<_> = reference.split('/').collect();
    if components.len() != 3 || !components.iter().all(|part| valid_component(part)) {
        return Err("invalid Flatpak app ref".into());
    }
    let id = components[0].to_owned();
    let app = App {
        scope,
        reference: format!("app/{reference}"),
        origin: row.origin.filter(|value| !value.is_empty() && value != "-"),
        commit: row.active.filter(|value| {
            (12..=64).contains(&value.len()) && value.bytes().all(|ch| ch.is_ascii_hexdigit())
        }),
    };
    Ok(Installation {
        name: if row.name.is_empty() {
            id.clone()
        } else {
            row.name
        },
        id,
        version: row
            .version
            .filter(|value| !value.is_empty() && value != "-"),
        names: app.executable().into_iter().collect(),
        owner: Owner::Flatpak(app),
    })
}

const COLUMNS: &str = "--columns=name:f,ref:f,version:f,origin:f,installation:f,active:f";

pub fn discover() -> (Vec<Installation>, Vec<String>) {
    let mut apps = Vec::new();
    let mut warnings = Vec::new();
    match list_rows(None) {
        Ok(rows) => {
            for row in rows {
                match parse_row(row) {
                    Ok(app) => apps.push(app),
                    Err(error) => warnings.push(format!("could not read Flatpak entry: {error}")),
                }
            }
        }
        Err(error) => warnings.push(format!("could not inventory Flatpak: {error}")),
    }
    (apps, warnings)
}

fn list_rows(scope: Option<&Scope>) -> Result<Vec<Row>> {
    let mut json = list_from_scope(scope);
    match captured(json.arg("--json")) {
        Ok(Some(output)) if !output.trim().is_empty() => return Ok(serde_json::from_str(&output)?),
        Ok(_) => return Ok(Vec::new()),
        Err(error) if error.to_string().contains("Unknown option --json") => {}
        Err(error) => return Err(error),
    }
    let output = required(&mut list_from_scope(scope))?;
    output
        .lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let fields: Vec<_> = line.rsplitn(6, '\t').collect();
            let [active, installation, origin, version, reference, name] = fields[..] else {
                return Err("unexpected Flatpak list columns".into());
            };
            Ok(Row {
                name: name.into(),
                reference: reference.into(),
                version: Some(version.into()),
                origin: Some(origin.into()),
                installation: installation.into(),
                active: Some(active.into()),
            })
        })
        .collect()
}

fn list_from_scope(scope: Option<&Scope>) -> Command {
    let mut list = command("list");
    list.args(["--app", COLUMNS]);
    if let Some(scope) = scope {
        list.arg(scope.option());
    }
    list
}

fn commit(output: &str) -> Result<&str> {
    let value = output.trim();
    if value.len() != 64 || !value.bytes().all(|ch| ch.is_ascii_hexdigit()) {
        return Err("Flatpak returned an invalid commit ID".into());
    }
    Ok(value)
}

fn installed(app: &App) -> Result<(String, String)> {
    let metadata = required(app.command("info").args([
        "--show-commit",
        "--show-origin",
        "--",
        &app.reference,
    ]))?;
    let mut fields = metadata.split_whitespace();
    let mut origin = None;
    let mut revision = None;
    for field in &mut fields {
        if let Ok(value) = commit(field) {
            revision = Some(value.to_owned());
        } else {
            origin = Some(field.to_owned());
        }
    }
    Ok((
        revision.ok_or("could not read installed Flatpak commit")?,
        origin.ok_or("could not read installed Flatpak origin")?,
    ))
}

pub fn update(
    item: &Installation,
    app: &App,
    check_only: bool,
    prompt: &mut Prompt<impl BufRead, impl Write>,
) -> Result<()> {
    let Some(origin) = &app.origin else {
        prompt.say("This Flatpak app has no configured origin. Update unavailable.")?;
        return Ok(());
    };

    let initial = installed(app)?;
    let (current, actual_origin) = &initial;
    if actual_origin != origin
        || app
            .commit
            .as_ref()
            .is_some_and(|seen| !current.starts_with(seen))
    {
        return Err("the Flatpak installation changed since discovery; run update again".into());
    }
    let output =
        required(
            app.command("remote-info")
                .args(["--show-commit", "--", origin, &app.reference]),
        )?;
    let candidate = commit(&output)?;
    if (check_only || candidate == current) && installed(app)? != initial {
        return Err(
            "the Flatpak installation changed during candidate lookup; run update again".into(),
        );
    }
    if candidate == current {
        prompt.say(format!(
            "{} is up to date at commit {}.",
            terminal(&item.name),
            &current[..12]
        ))?;
        return Ok(());
    }
    prompt.say(format!(
        "{} from {}: {} → {} (Flatpak commits).",
        terminal(&app.reference),
        terminal(origin),
        &current[..12],
        &candidate[..12]
    ))?;
    if check_only {
        return Ok(());
    }
    // The system helper rejects a caller-specified commit from unprivileged users.
    let pin_commit = app.scope == Scope::User || unsafe { libc::geteuid() } == 0;
    if !pin_commit {
        prompt.say(
            "Flatpak will resolve the system branch tip through its normal authorization flow.",
        )?;
    }
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    if !interactive
        && !prompt
            .confirm("Update the selected ref and allow Flatpak to resolve required runtimes?")?
    {
        prompt.say("Cancelled.")?;
        return Ok(());
    }
    prompt.output.flush()?;
    if installed(app)? != initial {
        return Err(
            "the Flatpak installation changed during candidate lookup; run update again".into(),
        );
    }

    let mut command = app.command("update");
    if !interactive {
        command.arg("--noninteractive");
    }
    if pin_commit {
        command.arg(format!("--commit={candidate}"));
    }
    let status = command
        .args(["--no-related", "--", &app.reference])
        .status()?;
    if !status.success() {
        return Err(format!("Flatpak update exited with {status}").into());
    }
    let (active, after_origin) = installed(app)?;
    if (pin_commit && active != candidate) || &after_origin != origin {
        return Err("Flatpak did not activate the selected commit and origin".into());
    }
    if &active == current {
        prompt.say(format!(
            "Flatpak left {} at commit {}.",
            terminal(&item.name),
            &active[..12]
        ))?;
        return Ok(());
    }
    if active != candidate {
        prompt
            .say("The system branch resolved to a different commit during the Flatpak update.")?;
    }

    let version = list_rows(Some(&app.scope))
        .ok()
        .and_then(|rows| {
            rows.into_iter().find(|row| {
                row.reference.strip_prefix("app/").unwrap_or(&row.reference)
                    == app.reference.trim_start_matches("app/")
            })
        })
        .and_then(|row| row.version)
        .filter(|version| !version.is_empty());
    let version = version.map_or_else(String::new, |version| format!(" {}", terminal(&version)));
    prompt.say(format!(
        "Installed {}{version} at Flatpak commit {}.",
        terminal(&item.name),
        &active[..12]
    ))?;
    Ok(())
}
