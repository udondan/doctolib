//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial and not affiliated with Doctolib.

mod account;
mod agent;
mod blocklist;
mod booking;
mod calendar;
mod completion;
mod credentials;
mod documents;
mod firefox;
mod help;
mod logging;
mod mcp;
mod output;
mod pause;
mod settings;
mod terminal;
mod text;
mod watch;
#[cfg_attr(not(sign_in_window), path = "no_window.rs")]
mod window;

use std::io::{self, IsTerminal as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::{PossibleValuesParser, TypedValueParser as _};
use clap::{ArgAction, Args, CommandFactory as _, Parser, Subcommand};
use doctolib_core::model::{Address, Appointments};
use doctolib_core::{
    Account, Age, CANCEL_REASONS, Client, Config, Country, DocumentFilter, Error, Hours, Keychain,
    Lang, Login, Order, Reader, SECTORS, SearchQuery, SlotsQuery, Wanted, Weekday, tr,
};
use jiff::Timestamp;
use jiff::civil::{Date, Time};

use crate::blocklist::Blocklist;
use crate::output::Format;
use crate::settings::{ConfigCommand, Given, Settings};
use crate::watch::What;

/// Unofficial CLI and MCP server for Doctolib.
///
/// Searches Doctolib in Germany, France and Italy without an account. To
/// manage your own appointments, sign in to your account. All running
/// instances share a limit of 1 request per second, 600 per hour and 2,000 per
/// day.
#[derive(Debug, Parser)]
#[command(name = "doctolib", version, about)]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args)]
struct Global {
    /// Output format: text, json, yaml, or ics to export appointments.
    ///
    /// Defaults to text in a terminal and JSON everywhere else. Errors are
    /// printed to stderr in the same format.
    #[arg(short, long, global = true, value_enum, env = "DOCTOLIB_OUTPUT")]
    output: Option<Format>,
    /// Country to search: de, fr or it. Defaults to your `config` setting,
    /// then de.
    ///
    /// Has no effect on profile URLs, which already determine the country.
    #[arg(
        long, global = true, env = "DOCTOLIB_COUNTRY",
        value_parser = PossibleValuesParser::new(Country::ALL.map(Country::code))
            .map(|code| Country::from_code(&code).unwrap_or_default())
    )]
    country: Option<Country>,
    /// Language of texts and help: en, de, fr or it. Defaults to your `config`
    /// setting, then to the language of the Doctolib site you're using.
    #[arg(
        long, global = true, env = settings::ENV_LANG,
        value_parser = PossibleValuesParser::new(Lang::ALL.map(Lang::code))
            .map(|code| Lang::from_code(&code).unwrap_or_default())
    )]
    lang: Option<Lang>,
    /// Ignore your saved settings.
    #[arg(long, global = true)]
    no_config: bool,
    /// Log requests to stderr. Use -vv for more detail.
    ///
    /// You can also set the level with `DOCTOLIB_LOG`, e.g. `debug`, and write
    /// the log to a file with `DOCTOLIB_LOG_FILE`. Search terms are never
    /// logged.
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Look up specialties, practitioners and practices by name.
    Lookup {
        /// Text to look up, e.g. `Zahnarzt` or part of a name.
        text: String,
    },
    /// Search for practitioners and practices.
    ///
    /// The location is looked up on OpenStreetMap, which receives nothing
    /// else.
    Search {
        #[command(flatten)]
        search: SearchArgs,
        /// Page of results to show.
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// List available appointments of a practitioner or practice.
    Slots {
        /// Profile URL, as shown by `search`.
        url: String,
        /// Appointment type: its ID or part of its name, as shown by
        /// `profile`. Required if there is more than one.
        #[arg(long = "type", value_name = "TYPE")]
        appointment_type: Option<String>,
        /// Only appointments that accept this insurance (🇩🇪 only).
        #[arg(long, value_enum)]
        insurance: Option<Insurance>,
        /// Only appointments open to new patients.
        #[arg(long)]
        new_patient: bool,
        /// Only appointments for this age, in years (6) or months (18m).
        #[arg(long, value_parser = age)]
        age: Option<Age>,
        /// First day to show, e.g. 2027-01-31. Defaults to today.
        #[arg(long, value_parser = date)]
        from: Option<Date>,
        /// Number of days to show, up to 180. Every 15 days take about a
        /// second.
        #[arg(long, default_value_t = 7)]
        days: u32,
        #[command(flatten)]
        hours: HoursArgs,
        #[command(flatten)]
        refresh: RefreshArgs,
    },
    /// Find the earliest available appointments near a location.
    ///
    /// Starts with the practitioners who are most likely to have one soon, and
    /// tells you if there may be earlier ones among those it didn't check.
    Earliest(EarliestArgs),
    /// Show a profile with its practices and appointment types.
    ///
    /// Includes opening hours, languages and other details if the practice
    /// provides them.
    Profile {
        /// Profile URL, as shown by `search`.
        url: String,
        #[command(flatten)]
        refresh: RefreshArgs,
    },
    /// Save searches and check them for new appointments.
    ///
    /// Lists your saved searches if you don't specify a command. `check` runs
    /// them once and prints new appointments only. To check regularly, use
    /// cron or an agent.
    Watch {
        #[command(subcommand)]
        command: Option<WatchCommand>,
    },
    /// Hide a practitioner or practice from `search` and `earliest`.
    ///
    /// Shows your blocklist if you don't specify a URL. The list is stored on
    /// your computer, next to your settings.
    Block {
        /// Profile URL, as shown by `search`.
        url: Option<String>,
        /// A note to remind you why.
        #[arg(long, requires = "url")]
        note: Option<String>,
    },
    /// Remove a practitioner or practice from your blocklist.
    Unblock {
        /// Profile URL, as shown by `block`.
        url: String,
    },
    /// List your appointments (requires `doctolib login`).
    ///
    /// Shows upcoming appointments, or past ones with `--past`.
    Appointments {
        /// Show past appointments instead of upcoming ones.
        #[arg(long)]
        past: bool,
        /// Only appointments for this person, e.g. `Mia` or `Mia Muster`.
        #[arg(long = "for", value_name = "NAME")]
        person: Option<String>,
        /// With `-o ics`, export only the times, for calendars other people
        /// can see.
        #[arg(long)]
        times_only: bool,
    },
    /// List the people in your account (requires `doctolib login`).
    ///
    /// Use their names with `book --for` and `appointments --for`.
    People,
    /// List or download your documents (requires `doctolib login`).
    ///
    /// This includes prescriptions, invoices and anything else a practice has
    /// shared with you. Listing documents doesn't open them.
    #[command(args_conflicts_with_subcommands = true)]
    Documents(DocumentsArgs),
    /// Book an appointment (requires `doctolib login`).
    ///
    /// Reserves the slot, shows the details and asks you to confirm. If you
    /// decline, the slot is released. If the practice asks questions or
    /// requires a referral, you'll have to book on the website. If it has to
    /// approve the appointment first, this sends a request. Requests, and
    /// bookings in France and Italy, haven't been tested with real
    /// appointments yet.
    Book(BookArgs),
    /// Cancel an appointment (requires `doctolib login`).
    ///
    /// Shows the appointment and asks you to confirm. This hasn't been tested
    /// with real appointments in France and Italy yet.
    Cancel(CancelArgs),
    /// Sign in to your Doctolib account.
    ///
    /// This opens Doctolib's sign-in page in a small window. With `--from
    /// firefox`, it uses your Firefox session. If you pipe something in, or if
    /// no window can be opened, it reads a browser cookie from stdin. Your
    /// sign-in is stored in the system keychain.
    ///
    /// Each country's site has its own sign-in, for the same account. Use
    /// `--country fr` or `--country it` for the others.
    ///
    /// While you're signed in, searches on that site use your session too, so
    /// Doctolib can link them to your account.
    #[command(after_help = account::how(help::country(&env)))]
    Login(LoginArgs),
    /// Sign out of doctolib. Your browser stays signed in.
    Logout {
        /// Also delete your saved email and password. Doctolib will treat your
        /// next sign-in as a new device.
        #[arg(long)]
        all: bool,
    },
    /// Show or change your settings.
    ///
    /// Settings are defaults for all commands and the MCP server: country,
    /// insurance (public or private), languages (e.g. en,tr), location, radius
    /// (in km), after and before (e.g. 17:00), weekdays (e.g. mon,fri),
    /// sectors (🇫🇷 only), lang (en, de, fr or it) and output (text, json or yaml).
    ///
    /// Three settings control what AI agents may do: `agent_login on` lets
    /// them sign in with your saved credentials, `agent_booking on` lets them
    /// book and cancel appointments via MCP, and `agent_documents on` lets
    /// them list and download your documents via MCP.
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
    /// Start the MCP server on stdin and stdout.
    Mcp,
    /// Print a shell completion script.
    ///
    /// The script asks the `doctolib` in your `PATH` for completions and never
    /// contacts Doctolib. Load it when your shell starts, as shown below, to
    /// keep it up to date.
    #[command(after_help = completion::install())]
    Completion {
        /// Shell name or path, e.g. `zsh` or `/bin/zsh`.
        #[arg(value_parser = completion::ShellParser, env = "SHELL", hide_env_values = true, allow_hyphen_values = true)]
        shell: completion::Shell,
    },
}

/// Options for `earliest`.
#[derive(Debug, Args)]
struct EarliestArgs {
    #[command(flatten)]
    search: SearchArgs,
    #[command(flatten)]
    wanted: WantedArgs,
    /// First day to consider, e.g. 2027-01-31. Defaults to today.
    #[arg(long, value_parser = date)]
    from: Option<Date>,
    #[command(flatten)]
    refresh: RefreshArgs,
}

#[derive(Debug, Args)]
struct RefreshArgs {
    /// Load profiles again instead of using those from the last 24 hours.
    #[arg(long)]
    refresh: bool,
}

#[derive(Debug, Args)]
struct DocumentsArgs {
    #[command(flatten)]
    filter: FilterArgs,
    #[command(subcommand)]
    command: Option<DocumentsCommand>,
}

/// Filters for documents.
#[derive(Debug, Args)]
struct FilterArgs {
    /// Only documents for this person, e.g. `Mia`.
    #[arg(long = "for", value_name = "NAME")]
    person: Option<String>,
    /// Only documents of this type, as shown in the list, e.g. `prescription`.
    #[arg(long)]
    kind: Option<String>,
    /// Only documents from this date onwards, e.g. 2027-01-31.
    #[arg(long, value_name = "DAY", value_parser = date)]
    since: Option<Date>,
    /// Only documents you haven't opened yet.
    #[arg(long)]
    unread: bool,
}

impl From<FilterArgs> for DocumentFilter {
    fn from(args: FilterArgs) -> Self {
        Self {
            person: args.person,
            kind: args.kind,
            since: args.since,
            unread: args.unread,
        }
    }
}

#[derive(Debug, Subcommand)]
enum DocumentsCommand {
    /// Download documents to files that only you can read.
    ///
    /// Specify their IDs or select them with the options below. Existing files
    /// are never overwritten. Doctolib may mark downloaded documents as read.
    Download {
        /// Document IDs as shown in the list. The first few characters are
        /// enough.
        #[arg(value_name = "ID")]
        ids: Vec<String>,
        #[command(flatten)]
        filter: FilterArgs,
        /// Download all documents.
        #[arg(long, conflicts_with = "ids")]
        all: bool,
        /// Target directory. Created if it doesn't exist.
        #[arg(long, value_name = "DIRECTORY", default_value = ".")]
        to: PathBuf,
    },
}

/// Options for signing in.
#[derive(Debug, Args)]
struct LoginArgs {
    /// Use the session from this browser, which must be running.
    #[arg(long, value_enum, value_name = "BROWSER")]
    from: Option<Browser>,
    /// Sign in without a terminal, for AI agents. Uses your saved credentials.
    /// Enable it with `doctolib config set agent_login on`.
    #[arg(long, conflicts_with = "from")]
    agent: bool,
    /// Continue a sign-in started with `--agent`, using the code Doctolib
    /// sent.
    #[arg(long, conflicts_with_all = ["from", "agent"])]
    code: Option<String>,
    /// Runs the window process that `--agent` starts.
    #[arg(long, hide = true, conflicts_with_all = ["from", "agent", "code"])]
    window: bool,
}

#[derive(Debug, Subcommand)]
enum WatchCommand {
    /// Save a search for a specialty near a location, or for one profile.
    ///
    /// Accepts the same options as `earliest`. To watch a single profile, pass
    /// its URL instead of a specialty.
    Add(Box<WatchArgs>),
    /// List your saved searches.
    List,
    /// Run your saved searches once and print new appointments.
    ///
    /// The first check prints everything it finds. If a slot was taken and
    /// becomes available again, it counts as new.
    Check {
        /// Number of the saved search. Defaults to all.
        id: Option<u32>,
    },
    /// Delete a saved search.
    Remove {
        /// Number of the saved search, as shown by `watch`.
        id: u32,
    },
}

/// What to watch.
#[derive(Debug, Args)]
struct WatchArgs {
    #[command(flatten)]
    search: SearchArgs,
    #[command(flatten)]
    wanted: WantedArgs,
    /// Last day to consider, e.g. 2027-01-31. Defaults to 60 days ahead, which
    /// is also the maximum for a search. For a profile, you can go up to 180
    /// days.
    #[arg(long, value_name = "DAY", value_parser = date)]
    until: Option<Date>,
}

/// Criteria for the appointments to find.
#[derive(Debug, Args)]
struct WantedArgs {
    /// Only appointment types with these words in their name, e.g.
    /// `Sprechstunde`. Can be repeated. Defaults to the type Doctolib
    /// suggests, which is often a specialized one.
    #[arg(long = "type", value_name = "NAME")]
    appointment_types: Vec<String>,
    /// Only appointments that accept this insurance (🇩🇪 only). Takes about
    /// twice as long.
    #[arg(long, value_enum)]
    insurance: Option<Insurance>,
    /// Only appointments open to new patients.
    #[arg(long)]
    new_patient: bool,
    /// Only appointments for this age, in years (6) or months (18m). Takes
    /// about twice as long.
    #[arg(long, value_parser = age)]
    age: Option<Age>,
    /// Number of practitioners to check, up to 50.
    #[arg(long, default_value_t = 10)]
    limit: usize,
    /// Searches the next 60 days, or as many as `--within` specifies.
    #[command(flatten)]
    hours: HoursArgs,
}

impl WantedArgs {
    /// Combines the options with the user's settings.
    fn wanted(self, context: &Context, country: Country, used: &mut Vec<&'static str>) -> Wanted {
        let settings = &context.settings;
        Wanted {
            insurance: settings.insurance(self.insurance.map(Into::into), country, used),
            hours: settings.hours(self.hours.into(), used),
            appointment_types: self.appointment_types,
            new_patient: self.new_patient,
            age: self.age,
        }
    }
}

/// The user's availability.
#[derive(Debug, Args)]
struct HoursArgs {
    /// Only appointments at or after this time, e.g. 17:00.
    #[arg(long, value_name = "TIME", value_parser = settings::clock)]
    after: Option<Time>,
    /// Only appointments before this time, e.g. 12:00.
    #[arg(long, value_name = "TIME", value_parser = settings::clock)]
    before: Option<Time>,
    /// Only appointments on these days, e.g. mon,wed,fri.
    #[arg(long = "weekday", value_name = "DAYS", value_delimiter = ',', value_parser = weekday)]
    weekdays: Vec<Weekday>,
}

impl From<HoursArgs> for Hours {
    fn from(args: HoursArgs) -> Self {
        Self {
            after: args.after,
            before: args.before,
            weekdays: args.weekdays,
        }
    }
}

/// Parses a date in ISO format or as printed in any language.
fn date(text: &str) -> Result<Date, String> {
    let example = doctolib_core::day(jiff::civil::date(2027, 1, 31));
    doctolib_core::iso(text).parse().map_err(|_| {
        tr!(
            en: "expected a date like {example}",
            de: "Erwartet wird ein Datum wie {example}",
            fr: "une date comme {example} est attendue",
            it: "è prevista una data come {example}",
        )
    })
}

/// Parses a patient's age.
fn age(text: &str) -> Result<Age, String> {
    Age::parse(text).ok_or_else(|| {
        tr!(
            en: "expected an age like 6 or 18m",
            de: "Erwartet wird ein Alter wie 6 oder 18m",
            fr: "un âge comme 6 ou 18m est attendu",
            it: "è prevista un'età come 6 o 18m",
        )
    })
}

fn weekday(text: &str) -> Result<Weekday, String> {
    Weekday::parse(text).ok_or_else(|| {
        tr!(
            en: "expected a day like mon or friday",
            de: "Erwartet wird ein Tag wie mo oder freitag",
            fr: "un jour comme lun ou vendredi est attendu",
            it: "è previsto un giorno come lun o venerdì",
        )
    })
}

#[derive(Debug, Args)]
struct SearchArgs {
    /// Specialty in the local language, e.g. `Zahnarzt`, or its slug from
    /// `lookup`.
    specialty: String,
    /// Town, postal code or address. Defaults to your `config` setting.
    location: Option<String>,
    /// Only practitioners who speak this language, e.g. `en`. Can be repeated.
    #[arg(long = "language", value_name = "CODE")]
    languages: Vec<String>,
    /// Only practitioners who offer video consultations.
    #[arg(long)]
    telehealth: bool,
    /// Only practitioners with availability in the next 1 to 60 days.
    #[arg(long, value_name = "DAYS")]
    within: Option<u32>,
    /// Only practitioners in this insurance sector (🇫🇷 only). Can be repeated.
    #[arg(long = "sector", value_name = "SECTOR", value_parser = SECTORS)]
    sectors: Vec<String>,
    /// Only practitioners of this gender. Excludes practices and anyone whose
    /// gender isn't listed.
    #[arg(long, value_enum)]
    gender: Option<Gender>,
    /// Maximum distance from the location in km, up to 100. Use 0 to ignore
    /// your `config` setting.
    #[arg(long, value_name = "KM")]
    radius: Option<u32>,
    /// Include practitioners and practices on your blocklist.
    #[arg(long)]
    include_blocked: bool,
}

impl SearchArgs {
    /// Combines the options with the user's settings. Also returns the names
    /// of the settings that were used.
    fn query(
        self,
        page: u32,
        context: &Context,
    ) -> anyhow::Result<(SearchQuery, Vec<&'static str>)> {
        let given = |list: Vec<String>| Some(list).filter(|list| !list.is_empty());
        let filters = Given {
            location: self.location,
            languages: given(self.languages),
            radius: self.radius,
            sectors: given(self.sectors),
        };
        let mut query = SearchQuery {
            specialty: self.specialty,
            telehealth: self.telehealth,
            within: self.within,
            gender: self.gender.map(Into::into),
            page,
            ..SearchQuery::default()
        };
        let Context {
            settings, country, ..
        } = context;
        let used = settings.search(filters, *country, &mut query)?;
        if !self.include_blocked {
            query.blocked = Blocklist::load()?.slugs(*country);
        }
        Ok((query, used))
    }
}

/// Parses a patient's address.
fn address(text: &str) -> Result<Address, String> {
    let address = Address::parse(text);
    address.ok_or_else(|| {
        tr!(
            en: "expected an address like \"Musterweg 1, 12345 Musterstadt\"",
            de: "Erwartet wird eine Adresse wie \"Musterweg 1, 12345 Musterstadt\"",
            fr: "une adresse comme \"Musterweg 1, 12345 Musterstadt\" est attendue",
            it: "è previsto un indirizzo come \"Musterweg 1, 12345 Musterstadt\"",
        )
    })
}

/// Options for booking.
#[derive(Debug, Args)]
struct BookArgs {
    /// Profile URL, as shown by `search`.
    url: String,
    /// Start time, as shown by `slots`, e.g. "2027-01-31 09:00".
    time: String,
    /// Appointment type: its ID or part of its name. Required if there is more
    /// than one.
    #[arg(long = "type", value_name = "TYPE")]
    appointment_type: Option<String>,
    /// Your insurance type.
    #[arg(long, value_enum)]
    insurance: Option<Insurance>,
    /// The patient has been to this practice before.
    #[arg(long)]
    existing_patient: bool,
    /// Name of the patient, if you're booking for someone else in your
    /// account.
    #[arg(long = "for", value_name = "NAME")]
    person: Option<String>,
    /// The patient's address, e.g. "Musterweg 1, 12345 Musterstadt". Only used
    /// if the practice requires one and there is none in your account. If you
    /// leave it out, you'll be asked for it.
    #[arg(long, value_parser = address)]
    address: Option<Address>,
    /// Book without asking for confirmation.
    #[arg(long)]
    yes: bool,
}

/// Options for canceling.
#[derive(Debug, Args)]
struct CancelArgs {
    /// Start time, e.g. "2027-01-31 09:00", or the ID from `doctolib -o json
    /// appointments`.
    appointment: String,
    /// Reason to give the practice.
    #[arg(long, default_value = CANCEL_REASONS[0], value_parser = CANCEL_REASONS)]
    reason: String,
    /// Message to the practice.
    #[arg(long, default_value = "", hide_default_value = true)]
    message: String,
    /// Cancel without asking for confirmation.
    #[arg(long)]
    yes: bool,
}

/// Options shared by all commands.
#[derive(Debug)]
struct Context {
    settings: Settings,
    country: Country,
    /// Whether texts are in the language of the site, because the user hasn't
    /// chosen one.
    follows_site: bool,
}

impl Context {
    /// Tells the user which settings are in effect. Text output only, because
    /// scripts read stderr too.
    fn note(&self, used: &[&str], format: Format) {
        let text = format == Format::Text;
        if let Some(note) = self.settings.note(used).filter(|_| text) {
            eprintln!("{note}");
        }
    }
}

async fn watched(command: WatchCommand, context: &Context, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    match command {
        WatchCommand::Add(args) => {
            // Specialties can contain a slash as well, e.g. `Hautarzt /
            // Dermatologe`.
            let page = |text: &String| text.starts_with('/') || text.contains("doctolib.");
            let url = Some(args.search.specialty.clone()).filter(page);
            let own = url.as_deref().and_then(Country::of_url);
            let country = own.unwrap_or(context.country);
            let until = args.until;
            let (what, used) = args.what(url, country, context)?;
            context.note(&used, format);
            let saved = watch::add(&client(country).await?, country, what, until).await?;
            output::show(&saved, format, out, text::saved)
        }
        WatchCommand::List => output::show(&watch::list()?, format, out, text::watches),
        WatchCommand::Check { id } => {
            let country = watch::country(id)?.unwrap_or(context.country);
            if context.follows_site {
                Lang::from(country).set();
            }
            let found = watch::check(&client(country).await?, id).await?;
            output::show(&found, format, out, text::news)?;
            let failed = found.results.iter().any(|result| result.error.is_some());
            anyhow::ensure!(
                !failed,
                tr!(
                    en: "some saved searches couldn't be checked",
                    de: "Einige gespeicherte Suchen konnten nicht geprüft werden",
                    fr: "certaines recherches enregistrées n'ont pas pu être vérifiées",
                    it: "non è stato possibile controllare alcune ricerche salvate",
                )
            );
            Ok(())
        }
        WatchCommand::Remove { id } => {
            output::show(&watch::remove(id)?, format, out, text::removed)
        }
    }
}

impl WatchArgs {
    fn what(
        self,
        url: Option<String>,
        country: Country,
        context: &Context,
    ) -> anyhow::Result<(What, Vec<&'static str>)> {
        let limit = self.wanted.limit;
        let Some(url) = url else {
            let block = !self.search.include_blocked;
            let (query, mut used) = self.search.query(1, context)?;
            let wanted = self.wanted.wanted(context, country, &mut used);
            let what = What::Search {
                query,
                wanted,
                limit,
                block,
            };
            return Ok((what, used));
        };
        let mut used = Vec::new();
        let mut wanted = self.wanted.wanted(context, country, &mut used);
        let query = SlotsQuery {
            url,
            appointment_type: wanted.appointment_types.pop(),
            insurance: wanted.insurance,
            new_patient: wanted.new_patient,
            age: wanted.age,
            hours: wanted.hours,
            ..SlotsQuery::default()
        };
        if self.search.location.is_some() || !wanted.appointment_types.is_empty() {
            let message = tr!(
                en: "when watching a profile, leave out the location and use --type only once",
                de: "Lassen Sie bei einem Profil den Ort weg und verwenden Sie --type nur einmal",
                fr: "pour surveiller un profil, n'indiquez pas de lieu et n'utilisez --type qu'une fois",
                it: "per seguire un profilo, non indicare il luogo e usa --type una sola volta",
            );
            return Err(Error::InvalidInput(message).into());
        }
        Ok((What::Profile { query }, used))
    }
}

/// Tells the user if a profile is on their blocklist. Text output only.
fn note_blocked(url: &str, format: Format) {
    let note = blocklist::note(url);
    if let Some(note) = note.filter(|_| format == Format::Text) {
        eprintln!("{}", text::clean(&note));
    }
}

async fn block(
    url: Option<&str>,
    note: Option<String>,
    country: Country,
    format: Format,
) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let Some(url) = url else {
        return output::show(&Blocklist::load()?, format, out, text::blocklist);
    };
    let blocked = blocklist::block(&client_of(url, country).await?, url, note).await?;
    output::show(&blocked, format, out, text::blocked)
}

/// A browser to take the session from.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Browser {
    Firefox,
}

/// A practitioner's gender.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Gender {
    Female,
    Male,
}

impl From<Gender> for doctolib_core::Gender {
    fn from(gender: Gender) -> Self {
        match gender {
            Gender::Female => Self::Female,
            Gender::Male => Self::Male,
        }
    }
}

/// The patient's insurance type.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Insurance {
    Public,
    Private,
}

impl From<Insurance> for doctolib_core::Insurance {
    fn from(insurance: Insurance) -> Self {
        match insurance {
            Insurance::Public => Self::Public,
            Insurance::Private => Self::Private,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    help::language(help::arguments(), &env).set();
    completion::complete(|| help::texts(Cli::command()));
    let cli: Cli = help::parse();
    if let Some(lang) = cli.global.lang {
        lang.set();
    }
    let usual = Format::for_terminal(io::stdout().is_terminal());
    let settings = match &cli.command {
        // `config` loads the file itself, so that it can report its path if
        // it's invalid.
        Command::Config { .. } => Ok(Settings::load(&env).unwrap_or_default()),
        _ if cli.global.no_config => Ok(Settings::default()),
        _ => Settings::load(&env),
    };
    let stored = settings.as_ref().ok().and_then(|settings| settings.output);
    let format = cli.global.output.or(stored).unwrap_or(usual);
    let start = logging::init(cli.global.verbose).and(settings);
    let result = match start {
        Ok(settings) => {
            let country = settings.country(cli.global.country);
            let context = Context {
                follows_site: cli.global.lang.or(settings.lang).is_none(),
                settings,
                country,
            };
            run(cli.command, context, format).await
        }
        Err(error) => Err(error),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = io::stdout().flush();
            let body = output::failure(&error);
            let _ = output::show(&body, format, &mut io::stderr().lock(), text::error);
            ExitCode::FAILURE
        }
    }
}

/// Reads an environment variable.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn config(country: Country) -> Config {
    Config::new(country, &env)
}

/// Client for a country. Uses the user's session if they are signed in there.
async fn client(country: Country) -> anyhow::Result<Client> {
    let config = config(country);
    let client = Client::new(&config)?;
    let account = Account::new(&client, &config, Login::from_env(&env, country))?;
    let reader = account.reader(&client).await?;
    // Keep quiet in cron jobs, which would send an email.
    let expired = matches!(reader, Reader::Expired(_)) && io::stderr().is_terminal();
    let note = tr!(
        en: "Your Doctolib session has expired. Searching anonymously.\n",
        de: "Ihre Doctolib-Sitzung ist abgelaufen. Die Suche läuft anonym.\n",
        fr: "Votre session Doctolib a expiré. La recherche est anonyme.\n",
        it: "La tua sessione Doctolib è scaduta. La ricerca è anonima.\n",
    );
    eprint!("{}", if expired { &*note } else { "" });
    Ok(reader.client())
}

/// Client for the country of `url`, or for `country` if the URL doesn't
/// contain one.
async fn client_of(url: &str, country: Country) -> anyhow::Result<Client> {
    client(Country::of_url(url).unwrap_or(country)).await
}

/// The keychain with the sign-in for a country's site.
fn keychain(country: Country) -> Result<Keychain, Error> {
    Keychain::open(&env).map(|keychain| keychain.for_country(country))
}

/// The user's account and a matching client.
fn account(country: Country) -> anyhow::Result<(Client, Account)> {
    let config = config(country);
    let client = Client::new(&config)?;
    let account = Account::new(&client, &config, Login::from_env(&env, country))?;
    Ok((client, account))
}

async fn login(args: LoginArgs, country: Country, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let config = config(country);
    if args.agent || args.code.is_some() {
        let result = agent::sign_in(&env, country, args.code, Some(Lang::current())).await?;
        return output::show(&result, format, out, text::signed_in);
    }
    if args.window {
        let piped = !io::stdin().is_terminal();
        let with = piped.then(|| agent::given(io::stdin())).transpose()?;
        let with = with.flatten();
        if with.is_none() {
            agent::allowed(&env, settings::AGENT_LOGIN)?;
        }
        return window::serve(&config, keychain(country), with).await;
    }
    if let Some(Browser::Firefox) = args.from {
        let cookie = firefox::sign_in(&env, country)?;
        return account::login(&config, keychain(country), &cookie, format, out).await;
    }
    let (keychain, terminal) = (keychain(country), io::stdin().is_terminal());
    let window = terminal && window::check(&env).is_ok();
    if window && window::screenless(&env) {
        let result = agent::from_terminal(country).await?;
        return output::show(&result, format, out, text::signed_in);
    }
    if let Ok(keychain) = &keychain
        && window
    {
        let cookie = window::sign_in(&config.base_url, keychain).await?;
        return account::login(&config, Ok(keychain.clone()), &cookie, format, out).await;
    }
    let text = account::input(country, terminal, io::stdin())?;
    account::login(&config, keychain, &text, format, out).await
}

async fn appointments(
    past: bool,
    person: Option<&str>,
    country: Country,
) -> anyhow::Result<Appointments> {
    let run = async || Ok(account(country)?.1.appointments(past).await?);
    let mut result = signed_in(country, run).await?;
    if let Some(person) = person {
        result = result.only_for(person)?;
    }
    Ok(result)
}

/// Lists the people in the account.
async fn people(country: Country, format: Format) -> anyhow::Result<()> {
    let run = async || Ok(account(country)?.1.people().await?);
    let found = signed_in(country, run).await?;
    output::show(&found, format, &mut io::stdout(), text::people)
}

/// Lists or downloads documents.
async fn documents(args: DocumentsArgs, country: Country, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let Some(DocumentsCommand::Download {
        ids,
        filter,
        all,
        to,
    }) = args.command
    else {
        let filter = args.filter.into();
        let run = async || Ok(account(country)?.1.documents(&filter).await?);
        return output::show(
            &signed_in(country, run).await?,
            format,
            out,
            text::documents,
        );
    };
    let filter = DocumentFilter::from(filter);
    if ids.is_empty() && filter.is_empty() && !all {
        let message = tr!(
            en: "specify document IDs, or select documents with an option such as --unread",
            de: "Geben Sie Dokument-IDs an oder wählen Sie Dokumente mit einer Option wie --unread aus",
            fr: "indiquez des identifiants de documents, ou sélectionnez-les avec une option comme --unread",
            it: "indica gli ID dei documenti, oppure selezionali con un'opzione come --unread",
        );
        return Err(Error::InvalidInput(message).into());
    }
    let run = async || {
        let (_, account) = account(country)?;
        let mut found = account.documents(&filter).await?;
        if !ids.is_empty() {
            found = found.chosen(&ids)?;
        }
        Ok(documents::save(&account, &found, &to).await?)
    };
    output::show(
        &signed_in(country, run).await?,
        format,
        out,
        text::saved_files,
    )
}

/// Prints appointments in any format, including iCalendar.
fn show_own(list: &Appointments, times_only: bool, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    if format != Format::Ics {
        return output::show(list, format, out, text::appointments);
    }
    if list.has_more {
        eprintln!("{}", text::more_on_website());
    }
    let all = [&list.confirmed, &list.pending, &list.past];
    let entries: Vec<_> = all.into_iter().flatten().collect();
    calendar::write(&entries, times_only, Timestamp::now(), out)
}

/// Runs a command that needs an account. If the session has expired and
/// someone is at the terminal, or has provided their credentials in files,
/// signs in and runs the command again. That's safe, because nothing can have
/// changed without a session. `run` must open the account itself, since an
/// account that's already open keeps the expired session.
async fn signed_in<T>(
    country: Country,
    run: impl AsyncFn() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let error = match run().await {
        Err(error) => error,
        done => return done,
    };
    if !matches!(error.downcast_ref(), Some(Error::LoginRequired)) {
        return Err(error);
    }
    let there = io::stdin().is_terminal() && io::stderr().is_terminal();
    let given = env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty());
    if !there || given || window::check(&env).is_err() {
        agent::renew(&env, country).await?;
        return run().await;
    }
    let text = tr!(
        en: "Your Doctolib session has expired.",
        de: "Ihre Doctolib-Sitzung ist abgelaufen.",
        fr: "Votre session Doctolib a expiré.",
        it: "La tua sessione Doctolib è scaduta.",
    );
    if window::screenless(&env) {
        eprintln!("\n{text}");
        agent::from_terminal(country).await?;
        return run().await;
    }
    let keychain = keychain(country).map_err(|_| error)?;
    eprintln!("\n{text}");
    let config = config(country);
    let cookie = window::sign_in(&config.base_url, &keychain).await?;
    Account::login(&Client::new(&config)?, &config, &keychain, &cookie).await?;
    pause::clear();
    run().await
}

async fn book(args: BookArgs, context: &Context, format: Format) -> anyhow::Result<()> {
    note_blocked(&args.url, format);
    let country = Country::of_url(&args.url).unwrap_or(context.country);
    let mut used = Vec::new();
    let insurance = args.insurance.map(Into::into);
    let insurance = context.settings.insurance(insurance, country, &mut used);
    context.note(&used, format);
    let order = Order {
        url: args.url,
        start: args.time,
        appointment_type: args.appointment_type,
        insurance,
        existing_patient: args.existing_patient,
        person: args.person,
        address: args.address,
    };
    let run = async || {
        let (client, account) = account(country)?;
        booking::book(&account, &client, &order, args.yes).await
    };
    let booked = signed_in(country, run).await?;
    let Some(booked) = booked else {
        // A pending prompt may still be waiting for input.
        std::process::exit(1);
    };
    if format == Format::Ics {
        let out = &mut io::stdout();
        return calendar::write(&[&booked], false, Timestamp::now(), out);
    }
    output::show(&booked, format, &mut io::stdout(), text::booked)
}

async fn cancel(args: CancelArgs, country: Country, format: Format) -> anyhow::Result<()> {
    let (which, reason, message) = (&args.appointment, &args.reason, &args.message);
    let run = async || {
        let (_, account) = account(country)?;
        booking::cancel(&account, which, reason, message, args.yes).await
    };
    let canceled = signed_in(country, run).await?;
    let Some(canceled) = canceled else {
        std::process::exit(1);
    };
    output::show(&canceled, format, &mut io::stdout(), text::canceled)
}

/// Rejects `ics` upfront for commands that can't produce a calendar.
fn showable(command: &Command, format: Format) -> Result<(), Error> {
    let own = matches!(command, Command::Appointments { .. } | Command::Book(_));
    if format == Format::Ics && !own {
        let message = tr!(
            en: "ics output is only available for `appointments` and `book`",
            de: "Das Format ics gibt es nur für `appointments` und `book`",
            fr: "le format ics n'est disponible que pour `appointments` et `book`",
            it: "il formato ics è disponibile solo per `appointments` e `book`",
        );
        return Err(Error::InvalidInput(message));
    }
    Ok(())
}

/// Runs the MCP server.
async fn serve(context: Context) -> anyhow::Result<()> {
    let client = Client::new(&config(Country::default()))?;
    let accounts = Country::ALL.map(|country| {
        let client = client.for_country(country)?;
        let login = Login::from_env(&env, country);
        Ok((country, Account::new(&client, &config(country), login)?))
    });
    let accounts = accounts.into_iter().collect::<Result<_, Error>>()?;
    mcp::serve(client, accounts, context).await
}

/// Finds the earliest appointments near a location.
async fn earliest(args: EarliestArgs, context: &Context, format: Format) -> anyhow::Result<()> {
    let country = context.country;
    let (query, mut used) = args.search.query(1, context)?;
    let limit = args.wanted.limit;
    let wanted = args.wanted.wanted(context, country, &mut used);
    context.note(&used, format);
    let client = client(country).await?.refresh(args.refresh.refresh);
    let result = client.earliest(&query, limit, args.from, &wanted).await?;
    output::show(&result, format, &mut io::stdout(), text::earliest)
}

async fn run(command: Command, context: Context, format: Format) -> anyhow::Result<()> {
    showable(&command, format)?;
    let out = &mut io::stdout();
    let country = context.country;
    match command {
        Command::Lookup { text } => {
            let result = client(country).await?.lookup(&text).await?;
            output::show(&result, format, out, text::lookup)
        }
        Command::Search { search, page } => {
            let (query, used) = search.query(page, &context)?;
            context.note(&used, format);
            let result = client(country).await?.search(&query).await?;
            output::show(&result, format, out, text::search)
        }
        Command::Slots {
            url,
            appointment_type,
            insurance,
            new_patient,
            age,
            from,
            days,
            hours,
            refresh,
        } => {
            note_blocked(&url, format);
            let country = Country::of_url(&url).unwrap_or(country);
            let mut used = Vec::new();
            let insurance = insurance.map(Into::into);
            let insurance = context.settings.insurance(insurance, country, &mut used);
            let hours = context.settings.hours(hours.into(), &mut used);
            context.note(&used, format);
            let query = SlotsQuery {
                hours,
                url,
                appointment_type,
                insurance,
                new_patient,
                age,
                from,
                days,
            };
            let client = client(country).await?.refresh(refresh.refresh);
            let result = client.slots(&query).await?;
            output::show(&result, format, out, text::slots)
        }
        Command::Watch { command } => {
            watched(command.unwrap_or(WatchCommand::List), &context, format).await
        }
        Command::Earliest(args) => earliest(args, &context, format).await,
        Command::Block { url, note } => block(url.as_deref(), note, country, format).await,
        Command::Unblock { url } => {
            let entry = blocklist::unblock(&url)?;
            output::show(&entry, format, out, text::unblocked)
        }
        Command::Profile { url, refresh } => {
            note_blocked(&url, format);
            let client = client_of(&url, country).await?.refresh(refresh.refresh);
            let result = client.profile_page(&url).await?;
            output::show(&result, format, out, text::profile)
        }
        Command::Appointments {
            past,
            person,
            times_only,
        } => {
            anyhow::ensure!(
                !times_only || format == Format::Ics,
                tr!(
                    en: "--times-only requires -o ics",
                    de: "--times-only funktioniert nur mit -o ics",
                    fr: "--times-only nécessite -o ics",
                    it: "--times-only richiede -o ics",
                )
            );
            let list = appointments(past, person.as_deref(), country).await?;
            show_own(&list, times_only, format)
        }
        Command::People => people(country, format).await,
        Command::Documents(args) => documents(args, country, format).await,
        Command::Login(args) => login(args, country, format).await,
        Command::Logout { all } => {
            account::logout(&config(country), keychain(country), all, format, out)
        }
        Command::Book(args) => book(args, &context, format).await,
        Command::Cancel(args) => cancel(args, country, format).await,
        Command::Mcp => {
            // Models read this output, not users.
            Lang::En.set();
            serve(context).await
        }
        Command::Config { command } => {
            let command = command.unwrap_or(ConfigCommand::Show);
            settings::check(&command, io::stdin().is_terminal())?;
            settings::run(command, &env, format, out)
        }
        Command::Completion { shell } => Ok(completion::script(shell, out)?),
    }
}
