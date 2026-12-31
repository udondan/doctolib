//! Diagnostic log on stderr, controlled by `-v`, `-vv`, `DOCTOLIB_LOG` and
//! `DOCTOLIB_LOG_FILE`. It never goes to stdout, which is reserved for output
//! and the MCP transport. Search terms are not logged.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;
use std::sync::Mutex;

use anyhow::Context as _;
use doctolib_core::tr;
use tracing_subscriber::filter::{EnvFilter, LevelFilter};
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{Layer as _, fmt};

/// Environment variable with the log level or filter.
pub(crate) const ENV_LOG: &str = "DOCTOLIB_LOG";

/// Environment variable with a file to write the log to as well.
pub(crate) const ENV_LOG_FILE: &str = "DOCTOLIB_LOG_FILE";

/// Crates that a plain level such as `debug` applies to. Others only log if
/// named explicitly, e.g. `hyper=debug`.
const CRATES: &[&str] = &["doctolib", "doctolib_core"];

/// The effective filter: `info` for `-v`, `debug` for `-vv` or more, otherwise
/// the value of [`ENV_LOG`].
pub(crate) fn filter(verbose: u8, variable: Option<&str>) -> anyhow::Result<Option<EnvFilter>> {
    let spec = match (verbose, variable.map(str::trim)) {
        (0, None | Some("")) => return Ok(None),
        (0, Some(spec)) => spec,
        (1, _) => "info",
        _ => "debug",
    };
    let parts: Vec<&str> = spec
        .split(',')
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .collect();
    // An explicitly named crate keeps its own level.
    let named = |c: &&str| parts.iter().any(|d| d.split(['=', '[']).next() == Some(*c));
    let directives: Vec<String> = parts
        .iter()
        .flat_map(|directive| match directive.parse::<LevelFilter>() {
            Ok(_) => CRATES
                .iter()
                .filter(|c| !named(c))
                .map(|c| format!("{c}={directive}"))
                .collect(),
            Err(_) => vec![(*directive).to_owned()],
        })
        .collect();
    let filter = EnvFilter::builder()
        .with_default_directive(LevelFilter::OFF.into())
        .parse(directives.join(","))
        .context(tr!(
            en: "invalid {ENV_LOG} {spec:?}",
            de: "Ungültiger Wert {spec:?} für {ENV_LOG}",
            fr: "valeur {spec:?} incorrecte pour {ENV_LOG}",
            it: "valore {spec:?} non valido per {ENV_LOG}",
        ))?;
    Ok(Some(filter))
}

/// Starts logging if requested with `-v` or [`ENV_LOG`].
pub(crate) fn init(verbose: u8) -> anyhow::Result<()> {
    let variable = std::env::var(ENV_LOG).ok();
    let Some(filter) = filter(verbose, variable.as_deref())? else {
        return Ok(());
    };
    let file = std::env::var_os(ENV_LOG_FILE)
        .map(|path| open(Path::new(&path)))
        .transpose()?;
    let stderr = fmt::layer().with_writer(io::stderr).with_ansi(false);
    let file = file.map(|file| fmt::layer().with_writer(Mutex::new(file)).with_ansi(false));
    tracing_subscriber::registry()
        .with(stderr.and_then(file).with_filter(filter))
        .try_init()
        .context(tr!(
            en: "can't start logging",
            de: "Das Protokoll lässt sich nicht starten",
            fr: "impossible de démarrer la journalisation",
            it: "impossibile avviare il log",
        ))
}

/// Opens the log file for appending and makes sure only the user can read it,
/// even if it already existed with other permissions.
fn open(path: &Path) -> anyhow::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let open = || -> io::Result<File> {
        let file = options.open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(file)
    };
    open().with_context(|| {
        let path = path.display();
        tr!(
            en: "can't open the log file {path}",
            de: "Die Protokolldatei {path} lässt sich nicht öffnen",
            fr: "impossible d'ouvrir le fichier journal {path}",
            it: "impossibile aprire il file di log {path}",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(verbose: u8, variable: Option<&str>) -> Option<String> {
        filter(verbose, variable).unwrap().map(|f| f.to_string())
    }

    #[test]
    fn chooses_the_level() {
        assert_eq!(shown(0, None), None);
        assert_eq!(shown(0, Some(" ")), None);
        let info = shown(1, Some("trace")).unwrap();
        assert!(info.contains("doctolib=info") && info.contains("doctolib_core=info"));
        assert!(!info.contains("trace"));
        assert!(shown(2, None).unwrap().contains("doctolib=debug"));
        assert!(shown(3, None).unwrap().contains("doctolib=debug"));
        let named = shown(0, Some("doctolib_core=trace, debug")).unwrap();
        assert!(named.contains("doctolib_core=trace") && named.contains("doctolib=debug"));
        assert!(!named.contains("doctolib_core=debug"), "{named}");
        let error = filter(0, Some("doctolib_core=loud")).unwrap_err();
        assert_eq!(
            error.to_string(),
            r#"invalid DOCTOLIB_LOG "doctolib_core=loud""#
        );
    }

    #[test]
    fn log_file_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doctolib.log");
        open(&path).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(), 0o600);
            // Permissions of an existing file are tightened.
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            open(&path).unwrap();
            assert_eq!(mode(), 0o600);
        }
        let error = open(&dir.path().join("missing/doctolib.log")).unwrap_err();
        assert!(error.to_string().starts_with("can't open the log file "));
    }
}
