//! Catalog CLIs whose task names a model and an effort, as fakes that record how they were
//! started.

use std::path::Path;

use cm_proto::TeamMemberRef;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::super::Input;
use super::super::testing::{Lab, fresh, message};
use super::tests::begin;

/// Records its arguments, Goose's variable for the effort and what the file after `--patch`
/// says.
const CLI: &str = r#"
args = sys.argv[1:]
patch = json.load(open(args[args.index('--patch') + 1])) if '--patch' in args else None
with open(LAB + '/calls', 'a') as calls:
    calls.write(json.dumps({'args': args, 'effort': os.environ.get('GOOSE_THINKING_EFFORT'), 'patch': patch}) + '\n')
if args == ['--version']:
    print(open(LAB + '/version').read())
else:
    sys.stdin.read()
    print('Done.')
"#;

/// Each start of `cli`, which says it is `version`, for a task that names `model` and `effort`
/// and is told one more thing after its first turn.
async fn starts(cli: &str, version: &str, model: Option<&str>, effort: Option<&str>) -> Vec<Value> {
    let lab = Lab::new();
    std::fs::write(lab.dir.path().join("version"), version).unwrap();
    let program = lab.python(cli, CLI);
    let id = lab.cli_agent(cli, &program).await;
    let agent = lab.host().agent(&id).await.unwrap();
    let mut spec = lab.spec(TeamMemberRef::Agent(id), fresh("Do it"));
    spec.model = model.map(str::to_owned);
    spec.effort = effort.map(str::to_owned);
    let mut run = begin(&lab, &agent, spec);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Done."));
    run.send(message("m1", "and this"), false).await;
    assert_eq!(run.turn_ended().await.as_deref(), Some("Done."));
    run.input.send(Input::Stop).await.unwrap();
    run.ended().await;
    let calls = lab.read("calls");
    let calls = calls
        .lines()
        .map(|line| serde_json::from_str(line).unwrap());
    calls.collect()
}

fn args(starts: &[Value]) -> Vec<&Value> {
    starts.iter().map(|start| &start["args"]).collect()
}

#[tokio::test]
async fn opencode_is_given_a_tasks_model_as_its_version_takes_it() {
    let model = Some("openai/gpt-5.6");
    for (version, turn) in [
        (
            "1.18.30",
            json!([
                "run",
                "--model",
                "openai/gpt-5.6",
                "--variant",
                "high",
                "--auto"
            ]),
        ),
        (
            "2.6.6",
            json!([
                "run",
                "--model",
                "openai/gpt-5.6#high",
                "--archived",
                "--auto"
            ]),
        ),
    ] {
        let starts = starts("opencode", version, model, Some("high")).await;
        assert_eq!(
            args(&starts),
            [&json!(["--version"]), &turn, &turn],
            "its version is asked once: {version}"
        );
    }
    let unnamed = starts("opencode", "1.18.30", None, None).await;
    let turn = json!(["run", "--auto"]);
    assert_eq!(args(&unnamed), [&turn, &turn], "started as ever");
}

#[tokio::test]
async fn a_choice_goes_in_a_file_or_a_variable_where_the_cli_takes_it_so() {
    let model = Some("deepseek-v4-pro");
    let starts_of_dsh = starts("deepseek-harness", "", model, Some("max")).await;
    for start in &starts_of_dsh {
        assert_eq!(start["args"][0], "headless");
        assert_eq!(start["args"][1], "--patch");
        assert_eq!(start["patch"][0]["config"]["model"], "deepseek-v4-pro");
        assert_eq!(start["patch"][0]["config"]["reasoningEffort"], "max");
        let file = start["args"][2].as_str().unwrap();
        assert!(!Path::new(file).exists(), "removed after the run");
    }
    assert_eq!(starts_of_dsh.len(), 2);

    let starts_of_goose = starts("goose", "", Some("gpt-5.6"), Some("high")).await;
    for start in &starts_of_goose {
        assert_eq!(start["args"][1], "--model");
        assert_eq!(start["args"][2], "gpt-5.6");
        assert_eq!(start["effort"], "high");
    }
    assert_eq!(starts_of_goose.len(), 2);
}
