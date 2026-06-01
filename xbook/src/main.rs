use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use xbook::api::{
    BookmarkPage, BookmarkRequest, XApiClient, collect_bookmark_pages, get_bookmarks_page, get_me,
};
use xbook::app::{App, AppView};
use xbook::auth::AuthService;
use xbook::config::Config;
use xbook::error::Error;
use xbook::persistence::{Database, KEY_LAST_SYNC_AT, count_bookmarks, get_sync_value};
use xbook::storage::{FileCredentialStore, StoredCredentials};
use xbook::sync::{SyncApiStats, SyncEngine, SyncMode, SyncResult};

/// Formats a run error for stderr based on launch mode.
///
/// TUI launches use [`Error::user_message()`] to avoid leaking internal details;
/// CLI subcommands use [`std::fmt::Display`].
fn format_run_error(err: &Error, launch_tui: bool) -> String {
    if launch_tui {
        err.user_message()
    } else {
        format!("{err}")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let launch_tui = args.is_empty();
    xbook::logging::init_logging(launch_tui);
    if let Err(err) = run(&args) {
        log::error!("run failed: {}", err.log_message());
        eprintln!("{}", format_run_error(&err, launch_tui));
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), Error> {
    if let Some(force_full) = parse_sync_args(args) {
        return run_sync(force_full);
    }

    match args {
        [] => run_tui(),
        [command] if command == "auth" => run_auth_interactive(),
        [command, sub] if command == "auth" && sub == "status" => run_auth_status(),
        [command, sub] if command == "auth" && sub == "logout" => run_auth_logout(),
        [command, sub] if command == "api" && sub == "me" => run_api_me(),
        [command, sub] if command == "api" && sub == "bookmarks" => run_api_bookmarks(false),
        [command, sub, flag] if command == "api" && sub == "bookmarks" && flag == "--all" => {
            run_api_bookmarks(true)
        }
        _ => {
            print_usage();
            std::process::exit(1);
        }
    }
}

/// Parses `xbook sync` argv. Returns `Some(force_full)` when args are a sync subcommand.
fn parse_sync_args(args: &[String]) -> Option<bool> {
    match args {
        [command] if command == "sync" => Some(false),
        [command, flag] if command == "sync" && flag == "--full" => Some(true),
        _ => None,
    }
}

fn print_usage() {
    eprintln!("usage: xbook                    # launch terminal UI");
    eprintln!("       xbook auth [status|logout]");
    eprintln!("       xbook api me");
    eprintln!("       xbook api bookmarks [--all]");
    eprintln!("       xbook sync [--full]");
}

fn run_tui() -> Result<(), Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    let service = AuthService::new(config.clone(), store);
    let db = Arc::new(Mutex::new(Database::open_and_migrate(
        &config.database_path(),
    )?));
    let mut app = App::bootstrap(service, db)?;
    if app.view == AppView::List {
        app.ensure_sync_started()?;
        app.request_background_sync(false);
    }
    let result = xbook::ui::run_app(&mut app);
    app.shutdown_sync()?;
    result
}

fn auth_service() -> Result<AuthService<FileCredentialStore>, Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    Ok(AuthService::new(config, store))
}

fn authenticated_client() -> Result<XApiClient, Error> {
    let service = auth_service()?;
    let creds = service.ensure_valid_credentials()?;
    Ok(XApiClient::new(creds.access_token))
}

fn run_api_me() -> Result<(), Error> {
    let client = authenticated_client()?;
    let user = get_me(&client)?;
    println!("Authenticated as {} (@{})", user.name, user.username);
    Ok(())
}

fn run_sync(force_full: bool) -> Result<(), Error> {
    let config = Config::load()?;
    let store = FileCredentialStore::new(config.credentials_path());
    let service = AuthService::new(config.clone(), store);
    let creds = service.ensure_valid_credentials()?;
    let client = XApiClient::new(creds.access_token);
    let user = get_me(&client)?;

    let db = Database::open_and_migrate(&config.database_path())?;
    let engine = SyncEngine::new(&db, &client, &user.id);
    let result = engine.run_auto_with_user(&user, force_full)?;

    print_sync_summary(&db, &result)?;
    Ok(())
}

fn format_sync_mode(mode: SyncMode) -> &'static str {
    match mode {
        SyncMode::Full => "full",
        SyncMode::FullResume => "full_resume",
        SyncMode::Incremental => "incremental",
    }
}

fn format_rate_limit_remaining_display(remaining: Option<u32>) -> String {
    match remaining {
        Some(value) => value.to_string(),
        None => "n/a".to_string(),
    }
}

/// Observability lines appended to the `xbook sync` summary (rate-limit telemetry).
fn sync_summary_observability_lines(api_stats: &SyncApiStats) -> Vec<String> {
    let mut lines = vec![
        format!(
            "rate limit remaining (min): {}",
            format_rate_limit_remaining_display(api_stats.rate_limit_remaining_min)
        ),
        format!("rate limit retries: {}", api_stats.rate_limit_retries),
    ];
    if let Some(remaining) = api_stats.rate_limit_remaining_min
        && remaining <= 10
    {
        lines.push(
            "note: bookmark endpoint quota is low; see docs/X-Bookmarks-API-Reference.md#rate-limits"
                .to_string(),
        );
    }
    lines
}

fn print_sync_summary(db: &Database, result: &SyncResult) -> Result<(), Error> {
    let bookmark_count = count_bookmarks(db)?;
    let last_sync_at = get_sync_value(db, KEY_LAST_SYNC_AT)?;

    println!("sync mode: {}", format_sync_mode(result.mode));
    println!("pages: {}", result.pages_fetched);
    println!("tweets upserted: {}", result.tweets_upserted);
    println!("tweets new: {}", result.tweets_new);
    println!("stopped early: {}", result.stopped_early);
    println!("completed: {}", result.completed);
    println!("db bookmarks: {bookmark_count}");
    match last_sync_at {
        Some(value) => println!("last sync at: {value}"),
        None => println!("last sync at: (none)"),
    }
    for line in sync_summary_observability_lines(&result.api_stats) {
        println!("{line}");
    }

    Ok(())
}

fn run_api_bookmarks(all_pages: bool) -> Result<(), Error> {
    let client = authenticated_client()?;
    let user = get_me(&client)?;

    let pages = if all_pages {
        collect_bookmark_pages(&client, &user.id, None)?
    } else {
        vec![get_bookmarks_page(
            &client,
            &user.id,
            &BookmarkRequest::default(),
        )?]
    };

    print_bookmarks_summary(&pages);
    Ok(())
}

fn print_bookmarks_summary(pages: &[BookmarkPage]) {
    let page_count = pages.len();
    let tweet_count: usize = pages.iter().map(|page| page.tweets.len()).sum();
    let has_next_token = pages
        .last()
        .and_then(|page| page.next_token.as_deref())
        .is_some_and(|token| !token.trim().is_empty());

    println!("pages: {page_count}");
    println!("tweets: {tweet_count}");
    println!(
        "next_token: {}",
        if has_next_token { "present" } else { "absent" }
    );
}

/// Returns `true` when interactive auth should start a browser OAuth flow instead of
/// propagating the error (i.e. when [`Error::needs_reauth`] is `true`).
fn should_start_browser_flow(result: &Result<StoredCredentials, Error>) -> bool {
    matches!(result, Err(err) if err.needs_reauth())
}

/// Aligns with Architecture §7.2: proactively refreshes expired credentials via
/// [`AuthService::ensure_valid_credentials`], then falls through to browser re-auth
/// when refresh fails with errors where [`Error::needs_reauth`] is `true` (e.g. HTTP
/// 401/403 on refresh).
fn run_auth_interactive() -> Result<(), Error> {
    let service = auth_service()?;

    let creds_result = service.ensure_valid_credentials();
    match creds_result {
        Ok(creds) => {
            println!("credentials already valid until {}", creds.expires_at);
            return Ok(());
        }
        Err(_) if should_start_browser_flow(&creds_result) => {
            println!("starting browser authentication");
        }
        Err(err) => return Err(err),
    }

    let session = service.start_auth()?;
    println!("Open this URL in your browser to authorize XBook:");
    println!("{}", session.authorize_url);
    println!();
    println!("After authorizing, paste the full redirect URL here:");
    io::stdout()
        .flush()
        .map_err(|err| Error::Auth(xbook::error::AuthError::Other(err.to_string())))?;

    let mut redirect_url = String::new();
    io::stdin()
        .read_line(&mut redirect_url)
        .map_err(|err| Error::Auth(xbook::error::AuthError::Other(err.to_string())))?;

    let creds = service.complete_auth(&session, redirect_url.trim())?;
    let client = XApiClient::new(creds.access_token);
    let user = get_me(&client)?;
    println!("Authenticated as {} (@{})", user.name, user.username);
    Ok(())
}

fn run_auth_status() -> Result<(), Error> {
    let service = auth_service()?;

    match service.load_credentials()? {
        None => println!("no credentials"),
        Some(creds) if creds.is_expired() => println!("expired"),
        Some(creds) => println!("valid until {}", creds.expires_at),
    }

    Ok(())
}

fn run_auth_logout() -> Result<(), Error> {
    let service = auth_service()?;
    service.logout()?;
    println!("credentials cleared");
    Ok(())
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use xbook::error::{AuthError, Error, UiError};
    use xbook::storage::StoredCredentials;

    use xbook::sync::SyncApiStats;

    use super::{
        format_rate_limit_remaining_display, format_run_error, parse_sync_args,
        should_start_browser_flow, sync_summary_observability_lines,
    };

    #[test]
    fn should_start_browser_flow_true_for_token_rejected_401() {
        let result: Result<StoredCredentials, Error> = Err(AuthError::TokenRejected {
            status: 401,
            message: "unauthorized".into(),
        }
        .into());
        assert!(should_start_browser_flow(&result));
    }

    #[test]
    fn should_start_browser_flow_true_for_token_rejected_403() {
        let result: Result<StoredCredentials, Error> = Err(AuthError::TokenRejected {
            status: 403,
            message: "forbidden".into(),
        }
        .into());
        assert!(should_start_browser_flow(&result));
    }

    #[test]
    fn should_start_browser_flow_true_for_refresh_unavailable() {
        let result: Result<StoredCredentials, Error> = Err(AuthError::RefreshUnavailable.into());
        assert!(should_start_browser_flow(&result));
    }

    #[test]
    fn should_start_browser_flow_false_for_network_error() {
        let result: Result<StoredCredentials, Error> =
            Err(AuthError::Network("timeout".into()).into());
        assert!(!should_start_browser_flow(&result));
    }

    #[test]
    fn should_start_browser_flow_false_for_token_rejected_429() {
        let result: Result<StoredCredentials, Error> = Err(AuthError::TokenRejected {
            status: 429,
            message: "rate limited".into(),
        }
        .into());
        assert!(!should_start_browser_flow(&result));
    }

    #[test]
    fn parse_sync_args_defaults_to_auto_mode() {
        let args = vec!["sync".to_string()];
        assert_eq!(parse_sync_args(&args), Some(false));
    }

    #[test]
    fn parse_sync_args_accepts_full_flag() {
        let args = vec!["sync".to_string(), "--full".to_string()];
        assert_eq!(parse_sync_args(&args), Some(true));
    }

    #[test]
    fn parse_sync_args_rejects_unknown_flags() {
        let args = vec!["sync".to_string(), "--incremental".to_string()];
        assert_eq!(parse_sync_args(&args), None);
    }

    #[test]
    fn parse_sync_args_rejects_other_commands() {
        let args = vec!["api".to_string(), "me".to_string()];
        assert_eq!(parse_sync_args(&args), None);
    }

    #[test]
    fn format_run_error_tui_path_uses_safe_user_message() {
        let err = Error::from(UiError::Terminal("raw mode failed".into()));
        let msg = format_run_error(&err, true);

        assert_eq!(
            msg,
            "Could not display the interface. Check terminal size and try again."
        );
        assert!(!msg.contains("raw mode"));
        assert!(!msg.contains("terminal error"));
        assert_ne!(format!("{err}"), msg);
    }

    #[test]
    fn format_run_error_cli_path_uses_display() {
        let err = Error::from(UiError::Terminal("raw mode failed".into()));
        let msg = format_run_error(&err, false);

        assert!(msg.contains("terminal error"));
        assert!(msg.contains("raw mode failed"));
    }

    #[test]
    fn format_rate_limit_remaining_display_shows_value_or_na() {
        assert_eq!(format_rate_limit_remaining_display(Some(42)), "42");
        assert_eq!(format_rate_limit_remaining_display(None), "n/a");
    }

    #[test]
    fn sync_summary_observability_lines_include_retries() {
        let lines = sync_summary_observability_lines(&SyncApiStats {
            rate_limit_remaining_min: Some(25),
            rate_limit_retries: 2,
        });
        assert_eq!(lines[0], "rate limit remaining (min): 25");
        assert_eq!(lines[1], "rate limit retries: 2");
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn sync_summary_observability_lines_add_quota_hint_when_remaining_low() {
        let lines = sync_summary_observability_lines(&SyncApiStats {
            rate_limit_remaining_min: Some(10),
            rate_limit_retries: 0,
        });
        assert_eq!(lines.len(), 3);
        assert!(lines[2].contains("quota is low"));
        assert!(lines[2].contains("X-Bookmarks-API-Reference.md#rate-limits"));
    }

    #[test]
    fn sync_summary_observability_lines_skip_quota_hint_above_threshold() {
        let lines = sync_summary_observability_lines(&SyncApiStats {
            rate_limit_remaining_min: Some(11),
            rate_limit_retries: 0,
        });
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn should_start_browser_flow_false_when_credentials_valid() {
        let result: Result<StoredCredentials, Error> = Ok(StoredCredentials {
            access_token: "valid".into(),
            refresh_token: Some("refresh".into()),
            expires_at: Utc::now(),
        });
        assert!(!should_start_browser_flow(&result));
    }
}
