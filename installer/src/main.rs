mod account;
mod check;
mod config;
mod device;
mod devmode;
mod download;
mod error;
mod install;
mod prompt;
mod release;
mod sidestore;
mod steps;
mod storage;
mod trust;

use std::process::ExitCode;

use config::Config;
use error::Result;
use steps::Remaining;

const USAGE: &str = "usage: sidestore-installer [check]

  sidestore-installer        install SideStore on the one iPhone plugged in by USB
  sidestore-installer check  test that Apple accepts our anisette server (no iPhone needed)

environment: SIDESTORE_ANISETTE_URL overrides the anisette server (https only)";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Install,
    Check,
    Help,
    Version,
}

fn parse_args(args: &[String]) -> std::result::Result<Command, String> {
    match args {
        [] => Ok(Command::Install),
        [one] => match one.as_str() {
            "check" => Ok(Command::Check),
            "-h" | "--help" | "help" => Ok(Command::Help),
            "-V" | "--version" => Ok(Command::Version),
            other => Err(format!("unknown command '{other}'")),
        },
        _ => Err("too many arguments".to_string()),
    }
}

#[allow(deprecated)]
pub fn install_tls() -> bool {
    let _ = rustls::crypto::ring::default_provider().install_default();
    rustls::crypto::CryptoProvider::get_default().is_some()
}

fn step(number: u8, title: &str) {
    println!("\n== {number}/8 {title}");
}

async fn install(config: &Config) -> Result<()> {
    step(1, "Finding the iPhone");
    let device = device::pick_one(device::list(&config.usbmuxd).await?)?;
    let provider = device.to_provider(config.usbmuxd.clone(), config::DEVICE_LABEL);
    println!("found {}", device::describe(&provider, &config.usbmuxd, &device.udid).await);

    step(2, "Pairing");
    let paired = device::ensure_paired(&config.usbmuxd, &device, config::PAIR_TIMEOUT).await?;
    println!("{}", if paired.already { "already paired" } else { "paired" });

    step(3, "Getting SideStore");
    let ipa = download::ensure_cached(&release::SIDESTORE_IPA, &config.cache_dir).await?;

    step(4, "Signing in to Apple");
    println!("Use the Apple ID made for sideloading, not your main one. Your password is never saved.");
    let email = prompt::ask_email()?;
    let password = prompt::ask_password()?;
    let mut apple = account::sign_in(&config.anisette_url, &email, &password, storage::open(&config.data_dir)?).await?;
    drop(password);
    let session = account::developer_session(&mut apple).await?;

    step(5, "Signing and installing SideStore");
    let expected_id = install::sign_and_install(session, &email, &provider, ipa, storage::open(&config.data_dir)?).await?;
    println!("SideStore is installed");

    step(6, "Putting the pairing file into SideStore");
    let bundle_id = sidestore::installed_bundle_id(&provider, &expected_id).await?;
    let pairing = sidestore::pairing_bytes(&config.usbmuxd, &device.udid).await?;
    sidestore::place_pairing_file(&provider, &bundle_id, &pairing).await?;
    println!("placed {} in SideStore", sidestore::PAIRING_FILES.join(" and "));

    step(7, "Trusting the developer certificate");
    let certificate_trusted = match trust::trust_signer(&provider, &bundle_id).await {
        Ok(name) => {
            println!("trusted ({name})");
            true
        }
        Err(why) => {
            println!("could not trust it automatically: {why}.");
            println!("Do it by hand on the iPhone, as step 1 below says.");
            false
        }
    };

    step(8, "Developer Mode");
    let (developer_mode, note) = devmode::reveal_if_off(&provider).await;
    println!("{note}");

    println!("\nDone on the computer. Now, on the iPhone:");
    println!(
        "{}",
        steps::render(&steps::phone_steps(&Remaining {
            certificate_trusted,
            developer_mode,
        }))
    );
    Ok(())
}

async fn run(command: Command) -> Result<()> {
    let config = Config::load()?;
    match command {
        Command::Install => install(&config).await,
        Command::Check => check::run(&config.anisette_url).await,
        Command::Help | Command::Version => Ok(()),
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match parse_args(&args) {
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("sidestore-installer {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Ok(command) => command,
        Err(message) => {
            eprintln!("error: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if !install_tls() {
        eprintln!("error: cannot start the TLS library. Reinstall this program");
        return ExitCode::FAILURE;
    }
    if isideload::init().is_err() {
        eprintln!("error: cannot start Apple's sign-in library. Reinstall this program");
        return ExitCode::FAILURE;
    }
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_target(false)
        .without_time()
        .init();
    match run(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("error: {failure}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn no_arguments_installs() {
        assert_eq!(parse_args(&args(&[])), Ok(Command::Install));
    }

    #[test]
    fn check_help_and_version_are_recognised() {
        assert_eq!(parse_args(&args(&["check"])), Ok(Command::Check));
        assert_eq!(parse_args(&args(&["--help"])), Ok(Command::Help));
        assert_eq!(parse_args(&args(&["-V"])), Ok(Command::Version));
    }

    #[test]
    fn unknown_and_extra_arguments_are_refused() {
        assert!(parse_args(&args(&["install-now"])).unwrap_err().contains("install-now"));
        assert!(parse_args(&args(&["check", "x"])).is_err());
    }
}
