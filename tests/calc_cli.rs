//! The calculator as the shells call it: `_calc-edit` (Tab), `_calc-receipt` (Enter), and the
//! `$var`/`$(cmd)` request protocol, plus the standalone `calc` command.
use std::io::Write;
use std::process::{Command, Stdio};

fn run(args: &[&str], stdin: &[u8]) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_complete-me"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn editor(left: &str, right: &str) -> Vec<u8> {
    format!("{left}\0{right}\0").into_bytes()
}

#[test]
fn tab_inserts_answers_and_asks_the_shell_for_values() {
    assert_eq!(run(&["_calc-edit", ""], &editor("2+4=", "")), (0, "6\t6\n".into(), String::new()));
    assert_eq!(run(&["_calc-edit", ""], &editor("2+4=6*", "")).1, "6\t6\n");
    // The session answer and stored variables come from the shell.
    assert_eq!(run(&["_calc-edit", "10"], &editor("ans/4=", "")).1, "2.5\t2.5\n");
    assert_eq!(run(&["_calc-edit", "", "--var", "rate=0.5", "--var", "bad name=1", "--var", "x=abc"], &editor("10*rate=", "")).1, "5\t5\n");
    // Shell values: first a request, then the answer with the values.
    let (code, out, _) = run(&["_calc-edit", ""], &editor("$(wc -l < f)*$n=", ""));
    assert_eq!((code, out.as_str()), (3, "cmd\twc -l < f\nvar\tn\n"));
    assert_eq!(run(&["_calc-edit", "", "--sub", "  7 f", "--sub", "3"], &editor("$(wc -l < f)*$n=", "")).1, "21\t21\n");
    // Not a calculation: nothing, and nothing to run.
    for line in ["git commit -m $(date)=", "echo hi"] {
        assert_eq!(run(&["_calc-edit", ""], &editor(line, "")).0, 1, "{line}");
    }
    assert_eq!(run(&["_calc-edit", ""], b"no terminator").0, 1);
}

#[test]
fn enter_prints_state_and_a_numbered_receipt() {
    let (code, out, _) = run(&["_calc-receipt", "", "--var", "y=2"], &editor("x:=2+4=6*y=12", ""));
    assert_eq!(code, 0);
    assert_eq!(out, "ans\t12\nvar\tx\t6\nr\t 1  x := 2+4  = 6\nr\t 2  6*y       = 12\n");
    let (code, out, _) = run(&["_calc-receipt", ""], &editor("$(echo 4)*2=8", ""));
    assert_eq!((code, out.as_str()), (3, "cmd\techo 4\n"));
    assert_eq!(run(&["_calc-receipt", ""], &editor("FOO=1 cmd", "")).0, 1);
    assert_eq!(run(&["_calc-receipt", ""], b"").0, 1);
}

#[test]
fn standalone_calc_evaluates_and_prints_receipts() {
    assert_eq!(run(&["calc", "sqrt(144) + log(1000, 10)"], b"").1, "15\n");
    assert_eq!(run(&["calc", "--last", "68", "(ans/3)^2"], b"").1, format!("{}\n", (68.0_f64 / 3.0).powi(2)));
    assert_eq!(run(&["calc", "--", "1+1"], b"").1, "2\n");
    assert_eq!(run(&["calc", "--receipt", "2+4=6*6=36-5=31"], b"").1, " 1  2+4   = 6\n 2  6*6   = 36\n 3  36-5  = 31\n");
    let (code, _, err) = run(&["calc", "--receipt", "$(date)*2="], b"");
    assert_eq!(code, 2);
    assert!(err.contains("resolved by the shell hooks"), "{err}");
    let (code, _, err) = run(&["calc", "--receipt", "echo hi"], b"");
    assert_eq!((code, err.contains("not a calculation line")), (2, true));
    let (code, _, err) = run(&["calc", "--last", "x", "1"], b"");
    assert_eq!((code, err.contains("--last needs a finite number")), (2, true));
    let (code, _, err) = run(&["calc", "1/0"], b"");
    assert_eq!((code, err.contains("undefined or out of range")), (2, true));
    assert_eq!(run(&["calc"], b"").0, 2);
    let (code, out, _) = run(&["calc", "--help"], b"");
    assert!(code == 0 && out.contains("--receipt"));
}
