use std::io::Write;
use std::process::{Command, Stdio};

fn check(request: &str, success: bool, expected: &str) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sbmlutils"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.success(), success);
    let response = String::from_utf8(result.stdout).unwrap();
    assert_eq!(response.lines().count(), 1);
    assert!(response.contains(expected), "{response}");
}

#[test]
fn cli_contract() {
    check(
        r#"{"op":"merge","models":[{"id":"a"},{"id":"b"}]}"#,
        true,
        r#"<model id=\"b\""#,
    );
    check(
        r#"{"op":"build","model":{"id":"a"},"extra":42}"#,
        false,
        "unexpected field",
    );
    check("not JSON", false, r#""kind":"request""#);
    check(
        r#"{"contract":"sbmlutils/2","op":"summary","xml":""}"#,
        false,
        "unknown contract",
    );
}
