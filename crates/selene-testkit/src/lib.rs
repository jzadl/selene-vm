//! `selene-testkit`: scripted integration harness for a whole virtual selene.
//!
//! A scenario is a TOML list of CLI invocations with expected exit codes and
//! expected stdout/stderr substrings. It drives the real `selene-vm` binary,
//! so it works the same on a developer machine and in CI.

use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Scenario {
    pub name: String,
    pub description: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Step {
    pub name: String,
    pub argv: Vec<String>,
    pub expect_exit: i32,
    pub expect_stdout: Vec<String>,
    pub expect_stderr: Vec<String>,
    /// When true, a nonzero exit code is reported but does not fail the run.
    pub allow_failure: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    pub name: String,
    pub passed: bool,
    pub message: String,
}

pub fn parse_scenario(text: &str) -> Result<Scenario> {
    let s: Scenario = toml::from_str(text).context("parsing scenario TOML")?;
    if s.steps.is_empty() {
        anyhow::bail!("scenario has no steps");
    }
    Ok(s)
}

pub fn load_scenario(path: &Path) -> Result<Scenario> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading scenario {}", path.display()))?;
    parse_scenario(&text)
}

/// Pure evaluation, also used by unit tests without spawning a process.
pub fn evaluate_step(step: &Step, exit_code: i32, stdout: &str, stderr: &str) -> StepResult {
    let mut problems = Vec::new();
    if exit_code != step.expect_exit && !step.allow_failure {
        problems.push(format!("exit {} != expected {}", exit_code, step.expect_exit));
    }
    for needle in &step.expect_stdout {
        if !stdout.contains(needle) {
            problems.push(format!("stdout missing {:?}", needle));
        }
    }
    for needle in &step.expect_stderr {
        if !stderr.contains(needle) {
            problems.push(format!("stderr missing {:?}", needle));
        }
    }
    StepResult {
        name: step.name.clone(),
        passed: problems.is_empty(),
        message: if problems.is_empty() {
            format!("OK (exit {})", exit_code)
        } else {
            problems.join("; ")
        },
    }
}

pub fn run_scenario(scenario: &Scenario, binary: &Path, workdir: &Path) -> Result<Vec<StepResult>> {
    let mut out = Vec::new();
    for step in &scenario.steps {
        let result = Command::new(binary)
            .args(&step.argv)
            .current_dir(workdir)
            .output()
            .with_context(|| format!("running {:?} for step {:?}", binary, step.name))?;
        let code = result.status.code().unwrap_or(-1);
        let stdout = String::from_utf8_lossy(&result.stdout).to_string();
        let stderr = String::from_utf8_lossy(&result.stderr).to_string();
        out.push(evaluate_step(step, code, &stdout, &stderr));
    }
    Ok(out)
}

pub fn report_text(scenario: &Scenario, results: &[StepResult]) -> String {
    use std::fmt::Write as FmtWrite;
    let mut s = String::new();
    let passed = results.iter().filter(|r| r.passed).count();
    let _ = writeln!(s, "scenario: {} ({} / {} steps passed)", scenario.name, passed, results.len());
    for r in results {
        let _ = writeln!(s, "[{}] {} — {}", if r.passed { "PASS" } else { "FAIL" }, r.name, r.message);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_evaluate_a_scenario() {
        let scenario = parse_scenario(include_str!("../scenarios/phase1.toml")).unwrap();
        assert_eq!(scenario.name, "phase1");
        assert!(!scenario.steps.is_empty());
        let step = &scenario.steps[0];
        assert_eq!(step.expect_exit, 0);
        assert!(evaluate_step(step, 0, "OK 204 getvar entries\nOK 61 partitions", "").passed);
        assert!(!evaluate_step(step, 1, "OK 61 partitions", "").passed);
    }

    #[test]
    fn phase3_scenario_parses_and_is_parametrized() {
        let scenario = parse_scenario(include_str!("../scenarios/phase3.toml")).unwrap();
        assert_eq!(scenario.name, "phase3");
        assert!(scenario.steps.len() >= 10);
        let all_argv = scenario.steps.iter().flat_map(|s| s.argv.iter()).cloned().collect::<Vec<_>>().join(" ");
        assert!(all_argv.contains("--generation s"));
        assert!(all_argv.contains("--generation r"));
        assert!(scenario.steps.iter().any(|s| s.argv.first().map(String::as_str) == Some("boot")));
        assert!(scenario.steps.iter().any(|s| s.argv.first().map(String::as_str) == Some("phase3")));
    }

    #[test]
    fn phase2_scenario_parses() {
        let scenario = parse_scenario(include_str!("../scenarios/phase2.toml")).unwrap();
        assert_eq!(scenario.name, "phase2");
        assert!(scenario.steps.len() >= 6);
        assert!(scenario
            .steps
            .iter()
            .any(|s| s.argv.first().map(String::as_str) == Some("fastboot")));
        assert!(scenario
            .steps
            .iter()
            .any(|s| s.argv.first().map(String::as_str) == Some("brom")));
    }

    #[test]
    fn missing_stdout_substring_fails() {
        let step = Step { name: "x".into(), argv: vec![], expect_exit: 0, expect_stdout: vec!["needle".into()], expect_stderr: vec![], allow_failure: false };
        assert!(!evaluate_step(&step, 0, "haystack", "").passed);
        assert!(evaluate_step(&step, 0, "a needle here", "").passed);
    }

    #[test]
    fn runs_a_real_binary() {
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("fake-vm.sh");
        std::fs::write(&script, "#!/bin/sh\necho '61 partitions'\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();
        }
        let scenario = Scenario {
            name: "smoke".into(),
            description: "".into(),
            steps: vec![Step { name: "run".into(), argv: vec![], expect_exit: 0, expect_stdout: vec!["61 partitions".into()], expect_stderr: vec![], allow_failure: false }],
        };
        let results = run_scenario(&scenario, &script, dir.path()).unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0].passed, "{}", results[0].message);
    }
}
