//! Runs the built binary.

use std::process::{Command, Output};

fn doctolib(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_doctolib"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn prints_the_version() {
    let output = doctolib(&["--version"]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("doctolib {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn runs_without_arguments() {
    assert!(doctolib(&[]).status.success());
}

#[test]
fn rejects_unknown_arguments() {
    assert_eq!(doctolib(&["--unknown"]).status.code(), Some(2));
}
