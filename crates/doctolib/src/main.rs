//! `doctolib`: CLI and MCP server for Doctolib.
//!
//! Unofficial, not affiliated with Doctolib.

mod account;
mod agent;
mod blocklist;
mod booking;
mod calendar;
mod completion;
mod documents;
mod firefox;
mod logging;
mod mcp;
mod output;
mod settings;
mod terminal;
mod text;
mod watch;
#[cfg(target_os = "macos")]
mod window;

use std::io::{self, IsTerminal as _, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::builder::{PossibleValuesParser, TypedValueParser as _};
use clap::{ArgAction, Args, CommandFactory as _, Parser, Subcommand};
use doctolib_core::model::{Address, Appointments};
use doctolib_core::{
    Account, Age, CANCEL_REASONS, Client, Config, Country, DocumentFilter, Error, Hours, Keychain,
    Login, Order, SECTORS, SearchQuery, SlotsQuery, Wanted, Weekday,
};
use jiff::Timestamp;
use jiff::civil::{Date, Time};

use crate::blocklist::Blocklist;
use crate::output::Format;
use crate::settings::{ConfigCommand, Given, Settings};
use crate::watch::What;

/// CLI and MCP server for Doctolib (unofficial).
///
/// Searches Doctolib in Germany, France and Italy without a login. Your own
/// appointments require one, and are only available in Germany. All running
/// instances share a limit of one request per second, 600 per hour and 2000
/// per day.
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
    /// Output format: text, JSON or YAML, or a calendar (ics) for appointments.
    ///
    /// JSON is the default when the output is not a terminal. Errors are
    /// printed in the same format on stderr.
    #[arg(short, long, global = true, value_enum, env = "DOCTOLIB_OUTPUT")]
    output: Option<Format>,
    /// Country: de, fr or it. Default: your `config` setting, or de.
    ///
    /// Ignored for profile URLs, which already include the country.
    #[arg(
        long, global = true, env = "DOCTOLIB_COUNTRY",
        value_parser = PossibleValuesParser::new(Country::ALL.map(Country::code))
            .map(|code| Country::from_code(&code).unwrap_or_default())
    )]
    country: Option<Country>,
    /// Ignore the settings of `doctolib config`.
    #[arg(long, global = true)]
    no_config: bool,
    /// Log requests to stderr. Use -vv for more detail.
    ///
    /// Alternatively, set the level with `DOCTOLIB_LOG`, e.g. `debug`. Set
    /// `DOCTOLIB_LOG_FILE` to also write the log to a file. Search terms are
    /// never logged.
    #[arg(short, long, global = true, action = ArgAction::Count)]
    verbose: u8,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Find specialities, practitioners and practices by name.
    Keywords {
        /// Text to look for, e.g. `Zahnarzt` or part of a name.
        text: String,
    },
    /// Search for practitioners and practices by speciality and place.
    ///
    /// The place is looked up on OpenStreetMap. Nothing else is sent there.
    Search {
        #[command(flatten)]
        search: SearchArgs,
        /// Page of results to show.
        #[arg(long, default_value_t = 1)]
        page: u32,
    },
    /// List the free appointments of a practitioner or practice.
    Slots {
        /// URL of the profile, as shown by `search`.
        url: String,
        /// Type of appointment: its number or part of its name, as shown by
        /// `profile`. Only needed if there are several.
        #[arg(long)]
        reason: Option<String>,
        /// Only appointments for this type of insurance (Germany only).
        #[arg(long, value_enum)]
        insurance: Option<Insurance>,
        /// Only appointments that new patients can book.
        #[arg(long = "new")]
        new_patient: bool,
        /// Only appointments for this age in years, or in months, e.g. 6 or 18m.
        #[arg(long, value_parser = age)]
        age: Option<Age>,
        /// First day, e.g. 2027-01-31. Default: today.
        #[arg(long)]
        from: Option<Date>,
        /// Number of days, 1 to 180. Takes about a second for each 15 days.
        #[arg(long, default_value_t = 7)]
        days: u32,
        #[command(flatten)]
        hours: HoursArgs,
    },
    /// Find the earliest free appointments by speciality and place.
    ///
    /// Checks the practitioners who are likely to have the earliest
    /// appointments first, and tells you if others may have earlier ones.
    Earliest {
        #[command(flatten)]
        search: SearchArgs,
        #[command(flatten)]
        wanted: WantedArgs,
        /// First day, e.g. 2027-01-31. Default: today.
        #[arg(long)]
        from: Option<Date>,
    },
    /// Show a profile with its practices and bookable appointment types.
    ///
    /// Also shows opening hours, languages and other details, if given.
    Profile {
        /// URL of the profile, as shown by `search`.
        url: String,
    },
    /// Save a search and see what is new since you last checked.
    ///
    /// Without a command, it lists the saved searches. `check` searches once
    /// and prints only new appointments. To repeat it, use cron or an agent.
    Watch {
        #[command(subcommand)]
        command: Option<WatchCommand>,
    },
    /// Hide a practitioner or practice from `search` and `earliest`.
    ///
    /// Without a URL, it lists the blocked ones. The list is a file on your
    /// computer, next to the settings.
    Block {
        /// URL of the profile, as shown by `search`.
        url: Option<String>,
        /// Reason, as a reminder for you.
        #[arg(long, requires = "url")]
        note: Option<String>,
    },
    /// Show a blocked practitioner or practice again.
    Unblock {
        /// URL of the profile, as shown by `block`.
        url: String,
    },
    /// List your own appointments (requires `doctolib login`).
    ///
    /// Shows upcoming appointments, or past ones with `--past`.
    Appointments {
        /// Show only past appointments.
        #[arg(long)]
        past: bool,
        /// Only appointments for this person, e.g. `Mia` or `Mia Muster`.
        #[arg(long = "for", value_name = "NAME")]
        person: Option<String>,
        /// With `-o ics`, write only the times, for a calendar others can see.
        #[arg(long)]
        discreet: bool,
    },
    /// List the people in your account (requires `doctolib login`).
    ///
    /// Use their names with `book --for` and `appointments --for`.
    People,
    /// List or save the documents in your account (requires `doctolib login`).
    ///
    /// For example prescriptions and invoices. Listing them does not open them.
    #[command(args_conflicts_with_subcommands = true)]
    Documents(DocumentsArgs),
    /// Book a free appointment (requires `doctolib login`).
    ///
    /// Reserves the time slot, shows the details and asks you to confirm. If you
    /// decline, the slot is released. If the practice asks questions or needs
    /// a referral, you have to book on the website.
    Book(BookArgs),
    /// Cancel one of your appointments (requires `doctolib login`).
    ///
    /// Shows the appointment and asks you to confirm.
    Cancel(CancelArgs),
    /// Sign in to Doctolib to access your own appointments.
    ///
    /// On macOS, this opens a small window with Doctolib's sign-in page. With
    /// `--from firefox`, it uses your session from Firefox. On other systems,
    /// or with piped input, it reads a browser cookie from stdin. The session
    /// is stored in the system keychain.
    #[command(after_help = account::HOW)]
    Login(LoginArgs),
    /// Sign out of doctolib. Your browser stays signed in.
    Logout {
        /// Also remove the saved email and password, and make Doctolib see a
        /// new device the next time.
        #[arg(long)]
        all: bool,
    },
    /// Show or change your settings, such as country and insurance.
    ///
    /// Settings are the defaults for all commands and the MCP server: country,
    /// insurance (public, private), languages (e.g. en,tr), place, radius
    /// (in km), after and before (e.g. 17:00), weekdays (e.g. mon,fri), sectors (France only) and output (text, json, yaml). `agent_login on` lets
    /// agents sign in with the saved email and password, and `agent_booking on`
    /// lets them book and cancel over MCP. `agent_documents on` lets them list
    /// and save your documents over MCP.
    Config {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
    /// Run as an MCP server on stdin and stdout.
    Mcp,
    /// Print the completion script for a shell.
    ///
    /// The script calls `doctolib` from the `PATH` on every completion, which
    /// never contacts Doctolib. Load the script from doctolib when the shell
    /// starts, as shown below, so that it follows updates.
    #[command(after_help = completion::INSTALL)]
    Completion {
        /// The shell, by name or by path like `$SHELL`.
        #[arg(value_parser = completion::ShellParser, env = "SHELL", hide_env_values = true, allow_hyphen_values = true)]
        shell: completion::Shell,
    },
}

#[derive(Debug, Args)]
struct DocumentsArgs {
    #[command(flatten)]
    filter: FilterArgs,
    #[command(subcommand)]
    command: Option<DocumentsCommand>,
}

/// Which documents.
#[derive(Debug, Args)]
struct FilterArgs {
    /// Only documents for this person, e.g. `Mia`.
    #[arg(long = "for", value_name = "NAME")]
    person: Option<String>,
    /// Only this kind, as shown in the list, e.g. `prescription`.
    #[arg(long)]
    kind: Option<String>,
    /// Only documents from this day on, e.g. 2027-01-31.
    #[arg(long, value_name = "DAY")]
    since: Option<Date>,
    /// Only documents you have not opened yet.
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
    /// Save documents as files that only you can read.
    ///
    /// Name them by their ids, or choose them with the options. Files that are
    /// there already stay as they are. Doctolib may mark the documents as read.
    Download {
        /// The ids of the documents, or the start of each, as shown in the
        /// list.
        #[arg(value_name = "ID")]
        ids: Vec<String>,
        #[command(flatten)]
        filter: FilterArgs,
        /// Save every document.
        #[arg(long, conflicts_with = "ids")]
        all: bool,
        /// Directory for the files. It is created if needed.
        #[arg(long, value_name = "DIRECTORY", default_value = ".")]
        to: PathBuf,
    },
}

/// How to sign in.
#[derive(Debug, Args)]
struct LoginArgs {
    /// Use the session from this browser, which must be running.
    #[arg(long, value_enum, value_name = "BROWSER")]
    from: Option<Browser>,
    /// Sign in without a terminal, for agents (macOS only). Uses the saved
    /// email and password. Allow it with `doctolib config set agent_login on`.
    #[arg(long, conflicts_with = "from")]
    agent: bool,
    /// Continue a sign-in started with `--agent`, with the code from Doctolib.
    #[arg(long, conflicts_with_all = ["from", "agent"])]
    code: Option<String>,
    /// The process with the window, which `--agent` starts.
    #[arg(long, hide = true, conflicts_with_all = ["from", "agent", "code"])]
    window: bool,
}

#[derive(Debug, Subcommand)]
enum WatchCommand {
    /// Save a search for a speciality and place, or for one profile.
    ///
    /// Takes the options of `earliest`. For a profile, pass its URL instead of
    /// a speciality.
    Add(Box<WatchArgs>),
    /// List the saved searches.
    List,
    /// Search once and print the appointments that are new.
    ///
    /// The first check prints everything it finds. An appointment that was
    /// gone and is free again counts as new.
    Check {
        /// Number of the saved search. Default: all.
        id: Option<u32>,
    },
    /// Remove a saved search.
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
    /// Only appointments up to this day, e.g. 2027-01-31. Default: 60 days ahead,
    /// which is also the limit for a search. A profile can have 180 days.
    #[arg(long, value_name = "DAY")]
    until: Option<Date>,
}

/// Which appointments to look for at a place.
#[derive(Debug, Args)]
struct WantedArgs {
    /// Only appointment types with these words in their name, e.g.
    /// `Sprechstunde`. Repeat it to allow several. Default: the type
    /// Doctolib suggests, which may be a special one.
    #[arg(long = "reason", value_name = "NAME")]
    reasons: Vec<String>,
    /// Only appointments for this type of insurance (Germany only). Takes
    /// about twice as long.
    #[arg(long, value_enum)]
    insurance: Option<Insurance>,
    /// Only appointments that new patients can book.
    #[arg(long = "new")]
    new_patient: bool,
    /// Only appointments for this age in years, or in months, e.g. 6 or 18m.
    /// Takes about twice as long.
    #[arg(long, value_parser = age)]
    age: Option<Age>,
    /// Number of practitioners to check, 1 to 50.
    #[arg(long, default_value_t = 10)]
    check: usize,
    /// Looks for them in the next 60 days, or as many as `--within` says.
    #[command(flatten)]
    hours: HoursArgs,
}

impl WantedArgs {
    /// What to look for, with the settings where the command says nothing.
    fn wanted(self, context: &Context, country: Country, used: &mut Vec<&'static str>) -> Wanted {
        let settings = &context.settings;
        Wanted {
            insurance: settings.insurance(self.insurance.map(Into::into), country, used),
            hours: settings.hours(self.hours.into(), used),
            reasons: self.reasons,
            new_patient: self.new_patient,
            age: self.age,
        }
    }
}

/// When the user has time.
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

/// Reads the age of a patient.
fn age(text: &str) -> Result<Age, String> {
    Age::parse(text).ok_or_else(|| "it has to be like 6 or 18m".to_owned())
}

fn weekday(text: &str) -> Result<Weekday, String> {
    Weekday::parse(text).ok_or_else(|| "it has to be a day like mon or friday".to_owned())
}

#[derive(Debug, Args)]
struct SearchArgs {
    /// Speciality in the language of the country, e.g. `Zahnarzt`, or its slug
    /// from `keywords`.
    speciality: String,
    /// Town, postal code or address. Default: your `config` setting.
    place: Option<String>,
    /// Only practitioners who speak this language, e.g. `en`. Can be repeated.
    #[arg(long = "language", value_name = "CODE")]
    languages: Vec<String>,
    /// Only practitioners who offer video consultations.
    #[arg(long)]
    telehealth: bool,
    /// Only practitioners with a free appointment in the next 1 to 60 days.
    #[arg(long, value_name = "DAYS")]
    within: Option<u32>,
    /// Only practitioners in this sector of the French health insurance. Can be
    /// repeated.
    #[arg(long = "sector", value_name = "SECTOR", value_parser = SECTORS)]
    sectors: Vec<String>,
    /// Only female or only male practitioners. Hides practices and profiles
    /// without a gender.
    #[arg(long, value_enum)]
    gender: Option<Gender>,
    /// Only within this distance of the place, 1 to 100 km as the crow flies.
    /// 0 turns your `config` setting off.
    #[arg(long, value_name = "KM")]
    radius: Option<u32>,
    /// Include the practitioners and practices on your blocklist.
    #[arg(long)]
    no_block: bool,
}

impl SearchArgs {
    /// The search, with the settings where the command says nothing, and the
    /// names of those used.
    fn query(
        self,
        page: u32,
        context: &Context,
    ) -> anyhow::Result<(SearchQuery, Vec<&'static str>)> {
        let given = |list: Vec<String>| Some(list).filter(|list| !list.is_empty());
        let filters = Given {
            place: self.place,
            languages: given(self.languages),
            radius: self.radius,
            sectors: given(self.sectors),
        };
        let mut query = SearchQuery {
            speciality: self.speciality,
            telehealth: self.telehealth,
            within: self.within,
            gender: self.gender.map(Into::into),
            page,
            ..SearchQuery::default()
        };
        let Context { settings, country } = context;
        let used = settings.search(filters, *country, &mut query)?;
        if !self.no_block {
            query.blocked = Blocklist::load()?.slugs(*country);
        }
        Ok((query, used))
    }
}

/// Reads the address of a patient.
fn address(text: &str) -> Result<Address, String> {
    let address = Address::parse(text);
    address.ok_or_else(|| "use the format \"Musterweg 1, 12345 Musterstadt\"".to_owned())
}

/// What to book.
#[derive(Debug, Args)]
struct BookArgs {
    /// URL of the profile, as shown by `search`.
    url: String,
    /// Time of the appointment, as shown by `slots`, e.g. "2027-01-31 09:00".
    time: String,
    /// Type of appointment: its number or part of its name. Only needed if
    /// there are several.
    #[arg(long)]
    reason: Option<String>,
    /// Your type of insurance.
    #[arg(long, value_enum)]
    insurance: Option<Insurance>,
    /// The patient has been to this practice before.
    #[arg(long)]
    known: bool,
    /// Name of the patient, if it is someone else in your account. Default:
    /// you.
    #[arg(long = "for", value_name = "NAME")]
    person: Option<String>,
    /// Address of the patient, e.g. "Musterweg 1, 12345 Musterstadt". Only used
    /// if the practice requires one and your account has none. If you leave it
    /// out, `book` asks for it.
    #[arg(long, value_parser = address)]
    address: Option<Address>,
    /// Book without asking.
    #[arg(long)]
    yes: bool,
}

/// What to cancel.
#[derive(Debug, Args)]
struct CancelArgs {
    /// Time of the appointment, e.g. "2027-01-31 09:00", or its id from
    /// `doctolib -o json appointments`.
    appointment: String,
    /// Reason to give the practice.
    #[arg(long, default_value = CANCEL_REASONS[0], value_parser = CANCEL_REASONS)]
    reason: String,
    /// Message to the practice.
    #[arg(long, default_value = "", hide_default_value = true)]
    message: String,
    /// Cancel without asking.
    #[arg(long)]
    yes: bool,
}

/// What applies to all commands.
#[derive(Debug)]
struct Context {
    settings: Settings,
    country: Country,
}

impl Context {
    /// Names the settings that a command uses, for people only: scripts read
    /// stderr too.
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
            // A speciality can have a slash too, like `Hautarzt / Dermatologe`.
            let page = |text: &String| text.starts_with('/') || text.contains("doctolib.");
            let url = Some(args.search.speciality.clone()).filter(page);
            let own = url.as_deref().and_then(Country::of_url);
            let country = own.unwrap_or(context.country);
            let until = args.until;
            let (what, used) = args.what(url, country, context)?;
            context.note(&used, format);
            let saved = watch::add(&client(country)?, country, what, until).await?;
            output::show(&saved, format, out, text::saved)
        }
        WatchCommand::List => output::show(&watch::list()?, format, out, text::watches),
        WatchCommand::Check { id } => {
            let found = watch::check(&client(context.country)?, id).await?;
            output::show(&found, format, out, text::news)?;
            let failed = found.results.iter().any(|result| result.error.is_some());
            anyhow::ensure!(!failed, "not every saved search could be checked");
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
        let check = self.wanted.check;
        let Some(url) = url else {
            let block = !self.search.no_block;
            let (query, mut used) = self.search.query(1, context)?;
            let wanted = self.wanted.wanted(context, country, &mut used);
            let what = What::Search {
                query,
                wanted,
                check,
                block,
            };
            return Ok((what, used));
        };
        let mut used = Vec::new();
        let mut wanted = self.wanted.wanted(context, country, &mut used);
        let query = SlotsQuery {
            url,
            reason: wanted.reasons.pop(),
            insurance: wanted.insurance,
            new_patient: wanted.new_patient,
            age: wanted.age,
            hours: wanted.hours,
            ..SlotsQuery::default()
        };
        if self.search.place.is_some() || !wanted.reasons.is_empty() {
            let message = "a profile takes no place and only one --reason";
            return Err(Error::InvalidInput(message.to_owned()).into());
        }
        Ok((What::Profile { query }, used))
    }
}

/// Says that a profile is blocked, for people only.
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
    let blocked = blocklist::block(&client_of(url, country)?, url, note).await?;
    output::show(&blocked, format, out, text::blocked)
}

/// A browser whose sign-in can be taken over.
#[derive(Debug, Clone, Copy, clap::ValueEnum)]
enum Browser {
    Firefox,
}

/// The gender of a practitioner.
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

/// The kind of insurance of the patient.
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
    completion::complete(Cli::command);
    let cli = Cli::parse();
    let usual = Format::for_terminal(io::stdout().is_terminal());
    let settings = match &cli.command {
        // It reads the file itself, and says where it is if it is broken.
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
            run(cli.command, Context { settings, country }, format).await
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

/// The environment variables.
fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn config(country: Country) -> Config {
    Config::new(country, &env)
}

fn client(country: Country) -> anyhow::Result<Client> {
    Ok(Client::new(&config(country))?)
}

/// The client for the country of `url`, or for `country` if it names none.
fn client_of(url: &str, country: Country) -> anyhow::Result<Client> {
    client(Country::of_url(url).unwrap_or(country))
}

/// The configuration for the account, which works in Germany only.
fn account_config(country: Country) -> anyhow::Result<Config> {
    if country != Country::Germany {
        let message = "your own appointments are only available in Germany (`--country de`)";
        return Err(Error::InvalidInput(message.to_owned()).into());
    }
    Ok(config(country))
}

/// The account of the user, and a client for the same Doctolib.
fn account(country: Country) -> anyhow::Result<(Client, Account)> {
    let config = account_config(country)?;
    let client = Client::new(&config)?;
    let account = Account::new(&client, &config, Login::from_env(&env))?;
    Ok((client, account))
}

async fn login(args: LoginArgs, country: Country, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    let config = account_config(country)?;
    if args.agent || args.code.is_some() {
        let result = agent::sign_in(&env, args.code).await?;
        return output::show(&result, format, out, text::signed_in);
    }
    if args.window {
        agent::allowed(&env, settings::AGENT_LOGIN)?;
        #[cfg(target_os = "macos")]
        window::serve(&config, Keychain::open(&env)).await?;
        return Ok(());
    }
    if let Some(Browser::Firefox) = args.from {
        let cookie = firefox::sign_in(&env)?;
        return account::login(&config, Keychain::open(&env), &cookie, format, out).await;
    }
    let (keychain, terminal) = (Keychain::open(&env), io::stdin().is_terminal());
    #[cfg(target_os = "macos")]
    if let Ok(keychain) = &keychain
        && terminal
        && window::possible(&env)
    {
        let cookie = window::sign_in(&config.base_url, keychain).await?;
        return account::login(&config, Ok(keychain.clone()), &cookie, format, out).await;
    }
    let text = account::input(terminal, io::stdin())?;
    account::login(&config, keychain, &text, format, out).await
}

async fn appointments(
    past: bool,
    person: Option<&str>,
    country: Country,
) -> anyhow::Result<Appointments> {
    let run = async || Ok(account(country)?.1.appointments(past).await?);
    let mut result = signed_in(run).await?;
    if let Some(person) = person {
        result = result.only_for(person)?;
    }
    Ok(result)
}

/// Lists the people in the account.
async fn people(country: Country, format: Format) -> anyhow::Result<()> {
    let run = async || Ok(account(country)?.1.people().await?);
    let found = signed_in(run).await?;
    output::show(&found, format, &mut io::stdout(), text::people)
}

/// Lists documents, or saves them.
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
        return output::show(&signed_in(run).await?, format, out, text::documents);
    };
    let filter = DocumentFilter::from(filter);
    if ids.is_empty() && filter.is_empty() && !all {
        let message = "name the documents to save, or choose them with an option like --unread";
        return Err(Error::InvalidInput(message.to_owned()).into());
    }
    let run = async || {
        let (_, account) = account(country)?;
        let mut found = account.documents(&filter).await?;
        if !ids.is_empty() {
            found = found.chosen(&ids)?;
        }
        Ok(documents::save(&account, &found, &to).await?)
    };
    output::show(&signed_in(run).await?, format, out, text::saved_files)
}

/// Prints appointments, also as a calendar.
fn show_own(list: &Appointments, discreet: bool, format: Format) -> anyhow::Result<()> {
    let out = &mut io::stdout();
    if format != Format::Ics {
        return output::show(list, format, out, text::appointments);
    }
    if list.more {
        eprintln!("There are more appointments on the website.");
    }
    let all = [&list.confirmed, &list.pending, &list.past];
    let entries: Vec<_> = all.into_iter().flatten().collect();
    calendar::write(&entries, discreet, Timestamp::now(), out)
}

/// Runs a command that needs a sign-in. If that has ended and somebody is
/// there, signs in and runs it once more. Nothing was changed when a sign-in is
/// required, so the command can start again. `run` has to open the account
/// itself, since an open one keeps the session that has ended.
#[cfg(target_os = "macos")]
async fn signed_in<T>(run: impl AsyncFn() -> anyhow::Result<T>) -> anyhow::Result<T> {
    let error = match run().await {
        Err(error) => error,
        done => return done,
    };
    let required = matches!(error.downcast_ref(), Some(Error::LoginRequired));
    let there = io::stdin().is_terminal() && io::stderr().is_terminal();
    let given = env(doctolib_core::account::ENV_SESSION).is_some_and(|given| !given.is_empty());
    let can = required && there && !given && window::possible(&env);
    let Some(keychain) = Keychain::open(&env).ok().filter(|_| can) else {
        return Err(error);
    };
    eprintln!("\nYour Doctolib session has expired.");
    let config = account_config(Country::Germany)?;
    let cookie = window::sign_in(&config.base_url, &keychain).await?;
    Account::login(&Client::new(&config)?, &config, &keychain, &cookie).await?;
    run().await
}

/// Elsewhere, there is no window to sign in.
#[cfg(not(target_os = "macos"))]
async fn signed_in<T>(run: impl AsyncFn() -> anyhow::Result<T>) -> anyhow::Result<T> {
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
        reason: args.reason,
        insurance,
        known: args.known,
        person: args.person,
        address: args.address,
    };
    let run = async || {
        let (client, account) = account(country)?;
        booking::book(&account, &client, &order, args.yes).await
    };
    let booked = signed_in(run).await?;
    let Some(booked) = booked else {
        // Something can still wait for the answer.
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
    let canceled = signed_in(run).await?;
    let Some(canceled) = canceled else {
        std::process::exit(1);
    };
    output::show(&canceled, format, &mut io::stdout(), text::canceled)
}

/// Refuses a calendar before anything happens that cannot be shown as one.
fn showable(command: &Command, format: Format) -> Result<(), Error> {
    let own = matches!(command, Command::Appointments { .. } | Command::Book(_));
    if format == Format::Ics && !own {
        let message = "a calendar (ics) is only for `appointments` and `book`";
        return Err(Error::InvalidInput(message.to_owned()));
    }
    Ok(())
}

/// Serves the tools for agents.
async fn serve(context: Context) -> anyhow::Result<()> {
    // The account is in Germany, whatever the country of the searches.
    let config = config(Country::Germany);
    let german = Client::new(&config)?;
    let account = Account::new(&german, &config, Login::from_env(&env))?;
    mcp::serve(german, account, context).await
}

async fn run(command: Command, context: Context, format: Format) -> anyhow::Result<()> {
    showable(&command, format)?;
    let out = &mut io::stdout();
    let country = context.country;
    match command {
        Command::Keywords { text } => {
            let result = client(country)?.keywords(&text).await?;
            output::show(&result, format, out, text::keywords)
        }
        Command::Search { search, page } => {
            let (query, used) = search.query(page, &context)?;
            context.note(&used, format);
            let result = client(country)?.search(&query).await?;
            output::show(&result, format, out, text::search)
        }
        Command::Slots {
            url,
            reason,
            insurance,
            new_patient,
            age,
            from,
            days,
            hours,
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
                reason,
                insurance,
                new_patient,
                age,
                from,
                days,
            };
            let result = client(country)?.slots(&query).await?;
            output::show(&result, format, out, text::slots)
        }
        Command::Watch { command } => {
            watched(command.unwrap_or(WatchCommand::List), &context, format).await
        }
        Command::Earliest {
            search,
            wanted,
            from,
        } => {
            let (query, mut used) = search.query(1, &context)?;
            let check = wanted.check;
            let wanted = wanted.wanted(&context, country, &mut used);
            context.note(&used, format);
            let client = client(country)?;
            let result = client.earliest(&query, check, from, &wanted).await?;
            output::show(&result, format, out, text::earliest)
        }
        Command::Block { url, note } => block(url.as_deref(), note, country, format).await,
        Command::Unblock { url } => {
            let entry = blocklist::unblock(&url)?;
            output::show(&entry, format, out, text::unblocked)
        }
        Command::Profile { url } => {
            note_blocked(&url, format);
            let result = client_of(&url, country)?.profile_page(&url).await?;
            output::show(&result, format, out, text::profile)
        }
        Command::Appointments {
            past,
            person,
            discreet,
        } => {
            anyhow::ensure!(
                !discreet || format == Format::Ics,
                "--discreet is only for a calendar, with -o ics"
            );
            let list = appointments(past, person.as_deref(), country).await?;
            show_own(&list, discreet, format)
        }
        Command::People => people(country, format).await,
        Command::Documents(args) => documents(args, country, format).await,
        Command::Login(args) => login(args, country, format).await,
        Command::Logout { all } => account::logout(Keychain::open(&env), all, format, out),
        Command::Book(args) => book(args, &context, format).await,
        Command::Cancel(args) => cancel(args, country, format).await,
        Command::Mcp => serve(context).await,
        Command::Config { command } => {
            let command = command.unwrap_or(ConfigCommand::Show);
            settings::check(&command, io::stdin().is_terminal())?;
            settings::run(command, &env, format, out)
        }
        Command::Completion { shell } => Ok(completion::script(shell, out)?),
    }
}
