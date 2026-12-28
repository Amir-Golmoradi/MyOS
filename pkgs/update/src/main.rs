mod case_folding;
mod declarative;
mod discovery;
mod flatpak;
mod matching;
mod nix_profile;

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::Arc;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

struct Installation {
    name: String,
    id: String,
    version: Option<String>,
    names: Vec<String>,
    owner: Owner,
}

enum Owner {
    Nix(Arc<nix_profile::Profile>),
    Declarative(declarative::Scope),
    Flatpak(flatpak::App),
    Unknown { path: PathBuf, user: bool },
}

impl Installation {
    fn scope(&self) -> String {
        match &self.owner {
            Owner::Nix(profile) => {
                let state = if profile.manifest.elements[&self.id].active {
                    ""
                } else {
                    ", inactive"
                };
                format!("Nix user profile ({}{state})", profile.path.display())
            }
            Owner::Declarative(scope) => scope.to_string(),
            Owner::Flatpak(app) => format!("{} ({})", app.scope(), app.arch_branch()),
            Owner::Unknown { user: true, .. } => "User installation · owner unknown".into(),
            Owner::Unknown { user: false, .. } => "System installation · owner unknown".into(),
        }
    }

    fn source(&self) -> String {
        match &self.owner {
            Owner::Nix(profile) => profile.manifest.elements[&self.id].source_description(),
            Owner::Declarative(scope) => format!("{scope} configuration · rebuild required"),
            Owner::Flatpak(app) => app
                .origin
                .clone()
                .unwrap_or_else(|| "Unknown remote".into()),
            Owner::Unknown { path, .. } => path.display().to_string(),
        }
    }

    fn label(&self) -> String {
        format!(
            "{}  {}  {}  {}",
            terminal(&self.name),
            terminal(&self.id),
            terminal(&self.scope()),
            terminal(self.version.as_deref().unwrap_or("version unknown"))
        )
    }
}

fn terminal(value: &str) -> String {
    value
        .chars()
        .map(|ch| if ch.is_control() { '�' } else { ch })
        .collect()
}

fn nix() -> Command {
    let mut command = Command::new("nix");
    command.args(["--extra-experimental-features", "nix-command flakes"]);
    command
}

fn captured(command: &mut Command) -> Result<Option<String>> {
    let output = match command.output() {
        Ok(output) => output,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(format!("{}: {error}", command.get_program().to_string_lossy()).into());
        }
    };
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "{} exited with {}: {}",
            command.get_program().to_string_lossy(),
            output.status,
            detail.trim()
        )
        .into());
    }
    Ok(Some(String::from_utf8(output.stdout)?))
}

fn required(command: &mut Command) -> Result<String> {
    captured(command)?
        .ok_or_else(|| format!("{} is unavailable", command.get_program().to_string_lossy()).into())
}

struct Prompt<In, Out> {
    input: In,
    output: Out,
}

impl<In: BufRead, Out: Write> Prompt<In, Out> {
    fn say(&mut self, message: impl AsRef<str>) -> io::Result<()> {
        writeln!(self.output, "{}", message.as_ref())
    }

    fn read(&mut self, question: &str) -> io::Result<String> {
        write!(self.output, "{question}")?;
        self.output.flush()?;
        let mut line = String::new();
        self.input.read_line(&mut line)?;
        Ok(line)
    }

    fn confirm(&mut self, question: &str) -> io::Result<bool> {
        Ok(matches!(
            self.read(&format!("{question} [y/N]: "))?.trim(),
            value if value.eq_ignore_ascii_case("y") || value.eq_ignore_ascii_case("yes")
        ))
    }

    fn select<'a>(
        &mut self,
        matches: &[&'a Installation],
        action: Action,
    ) -> io::Result<Option<&'a Installation>> {
        if let [only] = matches {
            self.say(only.label())?;
            return Ok(self.confirm("Select this installation?")?.then_some(*only));
        }

        self.say(if action == Action::Check {
            "Which installation do you want to check?"
        } else {
            "Which installation do you want to update?"
        })?;
        for (index, installation) in matches.iter().enumerate() {
            self.say(format!("  {}. {}", index + 1, installation.label()))?;
        }
        let question = format!("\nSelect [1–{}, Enter to cancel]: ", matches.len());
        loop {
            let reply = self.read(&question)?;
            let reply = reply.trim();
            if reply.is_empty() {
                return Ok(None);
            }
            if let Some(selected) = reply
                .parse::<usize>()
                .ok()
                .and_then(|index| index.checked_sub(1))
                .and_then(|index| matches.get(index))
            {
                return Ok(Some(selected));
            }
            self.say("Enter an installation number or press Enter to cancel.")?;
        }
    }
}

const HELP: &str = "\
Usage: update [--profile PATH] [--config DIR] list
       update [--check] [--profile PATH] [--config DIR] <name>

  --check         Show the selected candidate without building or deploying it
  --profile PATH  Limit Nix profile discovery to this path (repeatable)
  --config DIR    Search this NixOS or Home Manager repository for declarations
  -h, --help      Show help

Enter cancels a selection or confirmation.";

fn options(args: impl IntoIterator<Item = OsString>) -> Result<Option<Options>> {
    let mut profiles = Vec::new();
    let mut config = None;
    let mut query = Vec::new();
    let mut parse_flags = true;
    let mut action = Action::Update;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if parse_flags {
            match arg.to_str() {
                Some("-h" | "--help") => return Ok(None),
                Some("--") => {
                    parse_flags = false;
                    continue;
                }
                Some("--check") => {
                    action = Action::Check;
                    continue;
                }
                Some("--profile") => {
                    profiles.push(PathBuf::from(
                        args.next().ok_or("--profile requires a path")?,
                    ));
                    continue;
                }
                Some("--config") => {
                    if config.is_some() {
                        return Err("specify one --config repository".into());
                    }
                    let directory =
                        PathBuf::from(args.next().ok_or("--config requires a directory")?);
                    if !directory.is_dir() {
                        return Err(format!(
                            "configuration directory does not exist: {}",
                            directory.display()
                        )
                        .into());
                    }
                    config = Some(directory);
                    continue;
                }
                Some(arg) if arg.starts_with('-') => {
                    return Err(
                        format!("unknown option {} (see update --help)", terminal(arg)).into(),
                    );
                }
                _ => {}
            }
        }
        query.push(arg.into_string().map_err(|_| "app name must be UTF-8")?);
    }
    if parse_flags && matches!(&query[..], [word] if word == "list") {
        if action == Action::Check {
            return Err(
                "--check requires an app name; use --check -- list for an app named list".into(),
            );
        }
        action = Action::List;
    }
    let query = query.join(" ");
    if query.trim().is_empty() {
        return Err("specify an app name or use update list (see update --help)".into());
    }
    if query.chars().count() > 256 {
        return Err("app name must be at most 256 characters".into());
    }
    Ok(Some(Options {
        profiles,
        config,
        action,
        query,
    }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    List,
    Check,
    Update,
}

struct Options {
    profiles: Vec<PathBuf>,
    config: Option<PathBuf>,
    action: Action,
    query: String,
}

fn run() -> Result<ExitCode> {
    let Some(options) = options(env::args_os().skip(1))? else {
        println!("{HELP}");
        return Ok(ExitCode::SUCCESS);
    };

    let (inventory, warnings) = discovery::inventory(&options.profiles);
    for warning in warnings {
        eprintln!("update: {}", terminal(&warning));
    }
    let mut prompt = Prompt {
        // Flatpak inherits stdin for its own transaction prompt. Leave later answers unread.
        input: BufReader::with_capacity(
            1,
            std::fs::File::from(io::stdin().as_fd().try_clone_to_owned()?),
        ),
        output: io::stdout(),
    };
    if options.action == Action::List {
        if inventory.is_empty() {
            prompt.say("No installations discovered.")?;
        }
        for item in &inventory {
            prompt.say(format!("{}  ·  {}", item.label(), terminal(&item.source())))?;
        }
        return Ok(ExitCode::SUCCESS);
    }

    let matches = matching::find(&options.query, &inventory);
    if matches.is_empty() {
        prompt.say(format!(
            "No installed matches for {}.",
            terminal(&options.query)
        ))?;
        return Ok(ExitCode::from(1));
    }

    let Some(selected) = prompt.select(&matches, options.action)? else {
        prompt.say("Cancelled.")?;
        return Ok(ExitCode::SUCCESS);
    };
    let check_only = options.action == Action::Check;
    match &selected.owner {
        Owner::Nix(profile) => nix_profile::update(selected, profile, check_only, &mut prompt)?,
        Owner::Flatpak(app) => flatpak::update(selected, app, check_only, &mut prompt)?,
        Owner::Declarative(scope) => {
            declarative::explain(selected, *scope, options.config.as_deref(), &mut prompt)?;
        }
        Owner::Unknown { path, .. } => prompt.say(format!(
            "Found at {}. Update unavailable until its package manager and update method can be identified.",
            terminal(&path.display().to_string())
        ))?,
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            if let Some(error) = error.downcast_ref::<io::Error>()
                && error.kind() == io::ErrorKind::BrokenPipe
            {
                return ExitCode::SUCCESS;
            }
            let message = error.to_string();
            for (index, line) in message.lines().enumerate() {
                let prefix = if index == 0 { "update: " } else { "" };
                eprintln!("{prefix}{}", terminal(line));
            }
            ExitCode::from(1)
        }
    }
}
