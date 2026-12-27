use std::collections::HashMap;
use std::error::Error;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
use std::sync::mpsc;
use std::time::SystemTime;

use crate::github_events::{Action, RawEvent, Type, github_events};
use chrono::{DateTime, TimeDelta, Utc};

pub mod github_events;

#[derive(Debug, PartialEq, Eq)]
pub struct Config {
    pub repos: Vec<String>,
    pub token: Option<String>,
}

fn config_from_args(
    args: impl IntoIterator<Item = OsString>,
    now: DateTime<Utc>,
) -> Result<(Config, DateTime<Utc>), String> {
    let mut args = args.into_iter();
    args.next();

    let mut repos = Vec::new();
    let mut token = None;
    let mut since = None;
    while let Some(argument) = args.next() {
        let argument = argument
            .into_string()
            .map_err(|_| "arguments must be valid UTF-8".to_owned())?;
        let (option, inline_value) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(option, value)| {
                (option, Some(value.to_owned()))
            });

        match option {
            "--repository" | "-r" => {
                repos.push(option_value(option, inline_value, &mut args)?);
            }
            "--token" | "-t" => {
                token = Some(option_value(option, inline_value, &mut args)?);
            }
            "--since" | "--since-days" | "--since-weeks" => {
                if since.is_some() {
                    return Err("specify only one of --since, --since-days or --since-weeks".into());
                }
                let value = option_value(option, inline_value, &mut args)?;
                since = Some(parse_since(option, &value, now)?);
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }

    if repos.is_empty() {
        return Err("at least one --repository (-r) is required".to_owned());
    }

    Ok((
        Config { repos, token },
        since.unwrap_or_else(|| now - TimeDelta::weeks(1)),
    ))
}

fn parse_since(option: &str, value: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    if option == "--since" {
        return DateTime::parse_from_rfc3339(value)
            .or_else(|_| DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%z"))
            .map(|date| date.to_utc())
            .map_err(|_| {
                "expected a timestamp with a time zone for --since, e.g. 2024-01-01T00:00:00Z"
                    .into()
            });
    }

    let count = value
        .parse::<u32>()
        .ok()
        .filter(|&n| n > 0)
        .ok_or_else(|| format!("{option} requires a positive integer"))?;
    let duration = if option == "--since-weeks" {
        TimeDelta::try_weeks(i64::from(count))
    } else {
        TimeDelta::try_days(i64::from(count))
    };
    duration
        .and_then(|d| now.checked_sub_signed(d))
        .ok_or_else(|| format!("value for {option} is too large"))
}

fn option_value(
    option: &str,
    inline_value: Option<String>,
    args: &mut impl Iterator<Item = OsString>,
) -> Result<String, String> {
    let value = match inline_value {
        Some(value) => value,
        None => args
            .next()
            .ok_or_else(|| format!("missing value for {option}"))?
            .into_string()
            .map_err(|_| format!("value for {option} must be valid UTF-8"))?,
    };
    if value.is_empty() {
        return Err(format!("value for {option} cannot be empty"));
    }
    Ok(value)
}

/// Fetches GitHub events and prints pull request counters for each repository.
pub fn run(args: impl IntoIterator<Item = OsString>) -> Result<(), Box<dyn Error + Send + Sync>> {
    let args: Vec<_> = args.into_iter().collect();
    if args
        .iter()
        .skip(1)
        .any(|arg| arg == "--help" || arg == "-h")
    {
        print_help();
        return Ok(());
    }
    if args
        .iter()
        .skip(1)
        .any(|arg| arg == "--version" || arg == "-V")
    {
        println!("pullpito {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // Use the same cutoff for every repository, including slow requests.
    let now = DateTime::from(SystemTime::now());
    let (config, since) = config_from_args(args, now).map_err(io::Error::other)?;
    let (sender, receiver) = mpsc::channel();
    let number_of_repos = config.repos.len();

    std::thread::scope(|scope| -> Result<(), Box<dyn Error + Send + Sync>> {
        for repo in config.repos {
            let sender = sender.clone();
            let token = config.token.as_deref();
            scope.spawn(move || {
                let result = github_events(&repo, token, since, now).map(|events| RepoEvents {
                    repo,
                    events_per_author: events_per_author(events),
                });
                let _ = sender.send(result);
            });
        }
        drop(sender);

        for _ in 0..number_of_repos {
            let repo_events = receiver.recv().map_err(io::Error::other)??;
            println!(
                "{}",
                print_events_per_author(&repo_events.repo, &repo_events.events_per_author)
            );
        }
        Ok(())
    })
}

fn print_help() {
    println!(
        "Pullpito 🐙 {}\nDisplay simple counters for GitHub Pull Requests\n\n\
         Usage: pullpito --repository <ORG/REPO>... [--token <TOKEN>] [--since <TIME> | --since-days <N> | --since-weeks <N>]\n\n\
         Options:\n  \
         -r, --repository <ORG/REPO>  GitHub repository (repeatable)\n  \
         -t, --token <TOKEN>          GitHub token for private repositories\n  \
         --since <TIME>               Include events at or after an RFC 3339 timestamp\n  \
         --since-days <N>             Include the last N days\n  \
         --since-weeks <N>            Include the last N weeks (default 1)\n  \
         -h, --help                   Print help\n  \
         -V, --version                Print version",
        env!("CARGO_PKG_VERSION")
    );
}

struct RepoEvents {
    repo: String,
    events_per_author: HashMap<String, Vec<RawEvent>>,
}

fn events_per_author(events: Vec<RawEvent>) -> HashMap<String, Vec<RawEvent>> {
    let mut grouped = HashMap::new();
    for event in events.into_iter().filter(|event| {
        matches!(
            event.event_type,
            Type::PullRequestEvent | Type::PullRequestReviewCommentEvent | Type::IssueCommentEvent
        )
    }) {
        grouped
            .entry(event.actor.login.clone())
            .or_insert_with(Vec::new)
            .push(event);
    }
    grouped
}

fn print_events_per_author(
    repo: &str,
    events_per_author: &HashMap<String, Vec<RawEvent>>,
) -> String {
    let mut output = format!("pull requests for {repo:?} ->\n");
    output.push_str("  opened per author:\n");
    print_pull_request_events_per_author(events_per_author, &Action::opened, &mut output);
    output.push_str("  commented per author:\n");
    print_pull_request_events_per_author(events_per_author, &Action::created, &mut output);
    output.push_str("  closed per author:\n");
    print_pull_request_events_per_author(events_per_author, &Action::closed, &mut output);
    output
}

fn print_pull_request_events_per_author(
    events_per_author: &HashMap<String, Vec<RawEvent>>,
    payload_action: &Action,
    output: &mut String,
) {
    for (author, events) in events_per_author {
        let count = events
            .iter()
            .filter(|event| {
                event.event_type == Type::PullRequestEvent
                    && &event.payload.action == payload_action
            })
            .count();
        if count > 0 {
            let _ = writeln!(output, "    {author}: {count}");
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use std::collections::HashMap;

    use crate::github_events::{Action, Actor, Payload, RawEvent, Type};
    use crate::{Config, config_from_args, events_per_author, print_events_per_author};

    #[test]
    fn parse_repeated_repositories_and_token() {
        let (config, since) = config_from_args(
            [
                "pullpito".into(),
                "--repository".into(),
                "org/one".into(),
                "-r".into(),
                "org/two".into(),
                "--token=secret".into(),
            ],
            now(),
        )
        .unwrap();
        assert_eq!(since.to_rfc3339(), "2024-02-23T12:00:00+00:00");
        assert_eq!(
            config,
            Config {
                repos: vec!["org/one".to_owned(), "org/two".to_owned()],
                token: Some("secret".to_owned()),
            }
        );
    }

    #[test]
    fn rejects_missing_repository() {
        assert!(config_from_args(["pullpito".into()], now()).is_err());
    }

    fn now() -> DateTime<Utc> {
        "2024-03-01T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn accepts_relative_and_absolute_cutoffs() {
        for (args, expected) in [
            (vec!["--since-days", "1"], "2024-02-29T12:00:00Z"),
            (vec!["--since-weeks=2"], "2024-02-16T12:00:00Z"),
            (
                vec!["--since", "2024-03-01T14:00:00+0200"],
                "2024-03-01T12:00:00Z",
            ),
            (vec!["--since=2024-03-01T12:00:00Z"], "2024-03-01T12:00:00Z"),
        ] {
            let args = ["pullpito", "-r", "org/repo"]
                .into_iter()
                .chain(args)
                .map(Into::into);
            let (_, since) = config_from_args(args, now()).unwrap();
            assert_eq!(since, expected.parse::<DateTime<Utc>>().unwrap());
        }
    }

    #[test]
    fn rejects_ambiguous_or_invalid_cutoffs() {
        for args in [
            vec!["--since", "2024-03-02"],
            vec!["--since-days=0"],
            vec!["--since-weeks", "-1"],
            vec!["--since-days", "1.5"],
            vec!["--since-weeks=4294967295"],
            vec!["--since-days=1", "--since-weeks=2"],
            vec!["--since"],
        ] {
            let args = ["pullpito", "-r", "org/repo"]
                .into_iter()
                .chain(args)
                .map(Into::into);
            assert!(config_from_args(args, now()).is_err());
        }
    }

    #[test]
    fn printable_with_opened_pull_request() {
        let events = HashMap::from([(
            "alice".to_owned(),
            vec![RawEvent {
                actor: Actor {
                    login: "alice".to_owned(),
                },
                payload: Payload {
                    action: Action::opened,
                },
                event_type: Type::PullRequestEvent,
                created_at: "2016-12-01T16:26:43Z".to_owned(),
            }],
        )]);

        let printable = print_events_per_author("my-org/my-repo", &events);
        assert!(printable.contains("pull requests for \"my-org/my-repo\" ->"));
        assert!(printable.contains("opened per author:\n    alice: 1\n"));
        assert!(printable.contains("commented per author:\n  closed per author:\n"));
    }

    #[test]
    fn groups_only_pull_request_related_events() {
        let event = RawEvent {
            actor: Actor {
                login: "alice".to_owned(),
            },
            payload: Payload {
                action: Action::opened,
            },
            event_type: Type::PullRequestEvent,
            created_at: "2016-12-01T16:26:43Z".to_owned(),
        };
        assert_eq!(events_per_author(vec![event]).len(), 1);
    }
}
