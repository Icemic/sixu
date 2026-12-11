use std::sync::{Arc, Mutex};

use sixu::error::RuntimeError;
use sixu::format::*;
use sixu::parser::parse;
use sixu::runtime::{LineContext, Runtime, RuntimeContext, RuntimeExecutor, StepResult};

/// Test executor that tracks execution events and supports condition evaluation
struct TestExecutor {
    /// Collected text outputs
    texts: Arc<Mutex<Vec<String>>>,
    /// Collected command names
    commands: Arc<Mutex<Vec<String>>>,
    /// Collected marker ids
    markers: Arc<Mutex<Vec<String>>>,
    /// Counter for condition evaluation (used to control while loops)
    counter: Arc<Mutex<i32>>,
    /// Condition evaluator: maps condition string to a closure
    /// For simplicity, we use string matching
    finished_called: Arc<Mutex<bool>>,
}

impl TestExecutor {
    fn new() -> Self {
        Self {
            texts: Arc::new(Mutex::new(Vec::new())),
            commands: Arc::new(Mutex::new(Vec::new())),
            markers: Arc::new(Mutex::new(Vec::new())),
            counter: Arc::new(Mutex::new(0)),
            finished_called: Arc::new(Mutex::new(false)),
        }
    }

    fn texts(&self) -> Vec<String> {
        self.texts.lock().unwrap().clone()
    }

    fn commands(&self) -> Vec<String> {
        self.commands.lock().unwrap().clone()
    }

    fn markers(&self) -> Vec<String> {
        self.markers.lock().unwrap().clone()
    }

    fn eval_condition_str(&self, condition: &str) -> bool {
        match condition.trim() {
            "true" => true,
            "false" => false,
            "counter < 3" => *self.counter.lock().unwrap() < 3,
            "counter < 5" => *self.counter.lock().unwrap() < 5,
            _ => false,
        }
    }
}

impl RuntimeExecutor for TestExecutor {
    fn handle_marker(
        &mut self,
        _ctx: &mut RuntimeContext,
        marker: &LineMarker,
    ) -> sixu::error::Result<()> {
        self.markers.lock().unwrap().push(marker.id.clone());
        Ok(())
    }

    fn handle_command(
        &mut self,
        _ctx: &mut RuntimeContext,
        command_line: &ResolvedCommandLine,
    ) -> sixu::error::Result<bool> {
        self.commands
            .lock()
            .unwrap()
            .push(command_line.command.clone());

        // increment command increments the counter
        if command_line.command == "increment" {
            let mut counter = self.counter.lock().unwrap();
            *counter += 1;
        }

        Ok(true) // auto-continue
    }

    fn handle_extra_system_call(
        &mut self,
        _ctx: &mut RuntimeContext,
        _systemcall_line: &ResolvedSystemCallLine,
    ) -> sixu::error::Result<bool> {
        Ok(true)
    }

    fn handle_text(
        &mut self,
        _ctx: &mut RuntimeContext,
        _line: &LineContext<'_>,
        _leading: Option<&str>,
        text: Option<&str>,
        _tailing: Option<&str>,
    ) -> sixu::error::Result<bool> {
        if let Some(t) = text {
            self.texts.lock().unwrap().push(t.to_string());
        }
        Ok(false) // pause after text
    }

    fn finished(&mut self, _ctx: &mut RuntimeContext) {
        *self.finished_called.lock().unwrap() = true;
    }
}

fn run_story(script: &str) -> (Vec<String>, Vec<String>) {
    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    let mut iterations = 0;
    loop {
        match runtime.step() {
            Ok(StepResult::Done) => {
                iterations += 1;
                if iterations > 100 {
                    panic!("Too many iterations, possible infinite loop");
                }
            }
            Ok(StepResult::NeedsCondition(condition)) => {
                let result = runtime.executor().eval_condition_str(&condition);
                runtime.resume_condition(result);
            }
            Ok(StepResult::NeedsScript(_)) => {
                runtime.resume_script(None, true);
            }
            Ok(StepResult::NeedsStoryFile(_)) => {
                unimplemented!("story file loading not supported in this test")
            }
            Err(RuntimeError::StoryFinished) | Err(RuntimeError::StoryNotStarted) => break,
            Err(e) => panic!("Unexpected error: {:?}", e),
        }
    }

    let texts = runtime.executor().texts();
    let commands = runtime.executor().commands();
    (texts, commands)
}

// ==================== cond / if tests ====================

#[test]
fn test_cond_true_executes_text() {
    let script = r#"
::entry {
#[cond("true")]
text_visible
text_after
}
"#;
    let (texts, _) = run_story(script);
    assert_eq!(texts, vec!["text_visible", "text_after"]);
}

#[test]
fn test_cond_false_skips_text() {
    let script = r#"
::entry {
#[cond("false")]
text_hidden
text_after
}
"#;
    let (texts, _) = run_story(script);
    assert_eq!(texts, vec!["text_after"]);
}

#[test]
fn test_if_alias_works_same_as_cond() {
    let script = r#"
::entry {
#[if("true")]
visible
#[if("false")]
hidden
after
}
"#;
    let (texts, _) = run_story(script);
    assert_eq!(texts, vec!["visible", "after"]);
}

#[test]
fn test_cond_on_block() {
    let script = r#"
::entry {
#[cond("true")]
{
  block_text
}
#[cond("false")]
{
  hidden_block
}
after
}
"#;
    let (texts, _) = run_story(script);
    assert_eq!(texts, vec!["block_text", "after"]);
}

#[test]
fn test_cond_on_command() {
    let script = r#"
::entry {
#[cond("true")]
@visible_cmd arg=1
#[cond("false")]
@hidden_cmd arg=2
@always_cmd arg=3
}
"#;
    let (_, commands) = run_story(script);
    assert_eq!(commands, vec!["visible_cmd", "always_cmd"]);
}

#[test]
fn test_marker_emitted_before_condition_evaluation_and_not_repeated_on_resume() {
    let script = r#"
::entry {
//#marker id=Lcond1
#[cond("false")]
hidden
after
}
"#;

    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    match runtime.step() {
        Ok(StepResult::NeedsCondition(condition)) => {
            assert_eq!(condition, "false");
            assert_eq!(runtime.executor().markers(), vec!["Lcond1"]);
            runtime.resume_condition(false);
        }
        other => panic!("Expected NeedsCondition, got {:?}", other),
    }

    match runtime.step() {
        Ok(StepResult::Done) => {}
        other => panic!("Expected Done after resume, got {:?}", other),
    }

    assert_eq!(runtime.executor().markers(), vec!["Lcond1"]);
    assert_eq!(runtime.executor().texts(), vec!["after"]);
}

#[test]
fn test_false_condition_emits_attribute_marker_but_not_content_marker() {
    let script = r#"
::entry {
//#marker id=Lcond
#[cond("false")]
//#marker id=Lcontent
hidden
after
}
"#;

    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    match runtime.step() {
        Ok(StepResult::NeedsCondition(condition)) => {
            assert_eq!(condition, "false");
            assert_eq!(runtime.executor().markers(), vec!["Lcond"]);
            runtime.resume_condition(false);
        }
        other => panic!("Expected NeedsCondition, got {:?}", other),
    }

    match runtime.step() {
        Ok(StepResult::Done) => {}
        other => panic!("Expected Done after resume, got {:?}", other),
    }

    assert_eq!(runtime.executor().markers(), vec!["Lcond"]);
    assert_eq!(runtime.executor().texts(), vec!["after"]);
}

#[test]
fn test_true_condition_emits_content_marker_after_script_resume() {
    let script = r#"
::entry {
//#marker id=Lcond
#[cond("true")]
//#marker id=Lscript
@{ ARCHIVE.value = 111 }
after
}
"#;

    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    match runtime.step() {
        Ok(StepResult::NeedsCondition(condition)) => {
            assert_eq!(condition, "true");
            assert_eq!(runtime.executor().markers(), vec!["Lcond"]);
            runtime.resume_condition(true);
        }
        other => panic!("Expected NeedsCondition, got {:?}", other),
    }

    match runtime.step() {
        Ok(StepResult::NeedsScript(script)) => {
            assert_eq!(script.trim(), "ARCHIVE.value = 111");
            assert_eq!(runtime.executor().markers(), vec!["Lcond"]);
            runtime.resume_script(None, true);
        }
        other => panic!("Expected NeedsScript, got {:?}", other),
    }

    match runtime.step() {
        Ok(StepResult::Done) => {}
        other => panic!("Expected Done after script resume, got {:?}", other),
    }

    assert_eq!(runtime.executor().markers(), vec!["Lcond", "Lscript"]);
    assert_eq!(runtime.executor().texts(), vec!["after"]);
}

#[test]
fn test_marker_on_after_line_emitted_at_after_position() {
    let script = r#"
::entry {
//#marker id=Lcond1
#[cond("false")]
hidden
//#marker id=Lcond2
after
}
"#;

    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    match runtime.step() {
        Ok(StepResult::NeedsCondition(condition)) => {
            assert_eq!(condition, "false");
            assert_eq!(runtime.executor().markers(), vec!["Lcond1"]);
            runtime.resume_condition(false);
        }
        other => panic!("Expected NeedsCondition, got {:?}", other),
    }

    // "after" has Lcond2, it should be emitted when "after" is processed
    match runtime.step() {
        Ok(StepResult::Done) => {
            assert_eq!(runtime.executor().texts(), vec!["after"]);
            assert_eq!(runtime.executor().markers(), vec!["Lcond1", "Lcond2"]);
        }
        other => panic!("Expected Done, got {:?}", other),
    }
}

#[test]
fn test_markers_survive_across_text_and_empty_argument_boundaries() {
    let script = r##"
::entry {
//#marker id=L4
"line"
//#marker id=L5
@textClear
//#marker id=L6
@textBoxHide
//#marker id=L7
@bgTint tint="#000" fadeTime=0
//#marker id=L8
@bg src="room.webp" fadeTime=0
//#marker id=L9
#finish
}
"##;

    let (_, story) = parse("test", script).unwrap();
    let executor = TestExecutor::new();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    let mut iterations = 0;
    loop {
        match runtime.step() {
            Ok(StepResult::Done) => {
                iterations += 1;
                if iterations > 100 {
                    panic!("Too many iterations, possible infinite loop");
                }
            }
            Ok(StepResult::NeedsCondition(condition)) => {
                let result = runtime.executor().eval_condition_str(&condition);
                runtime.resume_condition(result);
            }
            Ok(StepResult::NeedsScript(_)) => {
                runtime.resume_script(None, true);
            }
            Ok(StepResult::NeedsStoryFile(_)) => {
                unimplemented!("story file loading not supported in this test")
            }
            Err(RuntimeError::StoryFinished) | Err(RuntimeError::StoryNotStarted) => break,
            Err(e) => panic!("Unexpected error: {:?}", e),
        }
    }

    assert_eq!(
        runtime.executor().markers(),
        vec!["L4", "L5", "L6", "L7", "L8", "L9"]
    );
}

#[test]
fn test_multiple_attributes_only_last_used() {
    // Multiple attributes: only the last one is used
    let script = r#"
::entry {
#[cond("true")]
#[cond("false")]
should_be_hidden
after
}
"#;
    let (texts, _) = run_story(script);
    // Last attribute is cond(false), so "should_be_hidden" is skipped
    assert_eq!(texts, vec!["after"]);
}

// ==================== while tests ====================

#[test]
fn test_while_loop_with_block() {
    let script = r#"
::entry {
#[while("counter < 3")]
{
  @increment
}
after_loop
}
"#;
    let (texts, commands) = run_story(script);
    // Counter starts at 0, increments each iteration: 0→1→2→3, then condition fails
    assert_eq!(commands, vec!["increment", "increment", "increment"]);
    assert_eq!(texts, vec!["after_loop"]);
}

#[test]
fn test_while_false_skips_entirely() {
    let script = r#"
::entry {
#[while("false")]
{
  @never_runs
}
after
}
"#;
    let (texts, commands) = run_story(script);
    assert_eq!(commands, Vec::<String>::new());
    assert_eq!(texts, vec!["after"]);
}

#[test]
fn test_while_on_single_command() {
    let script = r#"
::entry {
#[while("counter < 3")]
@increment
"after loop"
}
"#;
    let (texts, commands) = run_story(script);
    assert_eq!(commands, vec!["increment", "increment", "increment"]);
    assert_eq!(texts, vec!["after loop"]);
}

// ==================== loop tests ====================

#[test]
fn test_loop_with_break() {
    let script = r#"
::entry {
#[loop]
{
  @increment
  #[cond("counter < 3")]
  #continue
  #break
}
after_loop
}
"#;
    let (texts, commands) = run_story(script);
    // Loop runs: increment, counter<3? continue. After 3 iterations, counter=3, break.
    // Wait, let's trace:
    // iter1: increment(0→1), counter<3→continue (skip break, restart loop)
    // iter2: increment(1→2), counter<3→continue
    // iter3: increment(2→3), counter<3 is false→skip continue, hit break
    assert_eq!(commands, vec!["increment", "increment", "increment"]);
    assert_eq!(texts, vec!["after_loop"]);
}

#[test]
fn test_loop_break_immediately() {
    let script = r#"
::entry {
#[loop]
{
  #break
}
"after loop"
}
"#;
    let (texts, commands) = run_story(script);
    assert_eq!(commands, Vec::<String>::new());
    assert_eq!(texts, vec!["after loop"]);
}

// ==================== #continue tests ====================

#[test]
fn test_continue_skips_rest_of_iteration() {
    let script = r#"
::entry {
#[while("counter < 5")]
{
  @increment
  #[cond("counter < 3")]
  #continue
  @after_continue
}
done
}
"#;
    let (texts, commands) = run_story(script);
    // iter1: increment(0→1), counter<3→continue (skip after_continue)
    // iter2: increment(1→2), counter<3→continue (skip after_continue)
    // iter3: increment(2→3), counter<3 false→skip continue, @after_continue runs
    // iter4: increment(3→4), counter<3 false→skip continue, @after_continue runs
    // iter5: increment(4→5), counter<3 false→skip continue, @after_continue runs
    // then counter<5 fails, exit while
    assert_eq!(
        commands,
        vec![
            "increment",
            "increment",
            "increment",
            "after_continue",
            "increment",
            "after_continue",
            "increment",
            "after_continue"
        ]
    );
    assert_eq!(texts, vec!["done"]);
}

// ==================== edge case tests ====================

#[test]
fn test_cond_on_systemcall() {
    let script = r#"
::entry {
text_before
#[cond("false")]
#goto paragraph="other"
text_after
}
"#;
    let (texts, _) = run_story(script);
    // goto is skipped by cond(false), so text_after is reached
    assert_eq!(texts[0], "text_before");
    assert_eq!(texts[1], "text_after");
}

#[test]
fn test_nested_cond_in_while() {
    let script = r#"
::entry {
#[while("counter < 3")]
{
  #[cond("true")]
  @increment
}
done
}
"#;
    let (texts, commands) = run_story(script);
    assert_eq!(commands, vec!["increment", "increment", "increment"]);
    assert_eq!(texts, vec!["done"]);
}
