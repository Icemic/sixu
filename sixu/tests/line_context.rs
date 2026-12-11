use std::sync::{Arc, Mutex};

use sixu::error::{Result as SixuResult, RuntimeError};
use sixu::format::*;
use sixu::parser::parse;
use sixu::runtime::{LineContext, Runtime, RuntimeContext, RuntimeExecutor, StepResult};

/// Raw fingerprint bytes recorded for one displayed text line.
type FingerprintSnapshot = [u8; 16];

/// Collects the content fingerprint carried by every text event.
#[derive(Default)]
struct RecordingExecutor {
    lines: Arc<Mutex<Vec<(String, FingerprintSnapshot)>>>,
}

impl RuntimeExecutor for RecordingExecutor {
    fn handle_command(
        &mut self,
        _ctx: &mut RuntimeContext,
        _command_line: &ResolvedCommandLine,
    ) -> SixuResult<bool> {
        Ok(true)
    }

    fn handle_extra_system_call(
        &mut self,
        _ctx: &mut RuntimeContext,
        _systemcall_line: &ResolvedSystemCallLine,
    ) -> SixuResult<bool> {
        Ok(true)
    }

    fn handle_text(
        &mut self,
        _ctx: &mut RuntimeContext,
        line: &LineContext<'_>,
        _leading: Option<&str>,
        text: Option<&str>,
        _tailing: Option<&str>,
    ) -> SixuResult<bool> {
        self.lines.lock().unwrap().push((
            text.unwrap_or_default().to_string(),
            *line.content_fingerprint.as_bytes(),
        ));
        Ok(false)
    }

    fn finished(&mut self, _ctx: &mut RuntimeContext) {}
}

fn run_story(script: &str) -> Vec<(String, FingerprintSnapshot)> {
    let (_, story) = parse("test", script).unwrap();
    let executor = RecordingExecutor::default();
    let lines = executor.lines.clone();
    let mut runtime = Runtime::new(executor);
    runtime.add_story(story);
    runtime.start("test", Some("entry")).unwrap();

    let mut iterations = 0;
    loop {
        match runtime.step() {
            Ok(StepResult::Done) => {
                iterations += 1;
                if iterations > 1000 {
                    panic!("Too many iterations, possible infinite loop");
                }
            }
            Ok(StepResult::NeedsCondition(_)) => runtime.resume_condition(true),
            Ok(StepResult::NeedsScript(_)) => runtime.resume_script(None, true),
            Ok(StepResult::NeedsStoryFile(_)) => {
                unimplemented!("story file loading not supported in this test")
            }
            Err(RuntimeError::StoryFinished) | Err(RuntimeError::StoryNotStarted) => break,
            Err(err) => panic!("Unexpected error: {:?}", err),
        }
    }

    let collected = lines.lock().unwrap().clone();
    collected
}

fn fingerprint_of(child: &Child) -> FingerprintSnapshot {
    *sixu::fingerprint_child_semantics(child).as_bytes()
}

fn first_text_child(script: &str) -> Child {
    let (_, story) = parse("test", script).unwrap();
    story.paragraphs[0]
        .block
        .children()
        .iter()
        .find(|child| matches!(child.content, ChildContent::TextLine(..)))
        .cloned()
        .expect("story should contain a text line")
}

#[test]
fn line_context_fingerprint_matches_child_semantics() {
    let script = r#"
::entry {
[少女] "hello"
}
"#;
    let child = first_text_child(script);
    let expected = fingerprint_of(&child);
    let collected = run_story(script);

    assert_eq!(collected.len(), 1);
    assert_eq!(collected[0].0, "hello");
    assert_eq!(collected[0].1, expected);
}

#[test]
fn line_fingerprint_ignores_comments_and_markers() {
    let plain = run_story(
        r#"
::entry {
"hello"
}
"#,
    );

    let decorated = run_story(
        r#"
::entry {
// a comment that should not affect the fingerprint
//#marker id=La1
"hello"
}
"#,
    );

    assert_eq!(plain.len(), 1);
    assert_eq!(decorated.len(), 1);
    assert_eq!(plain[0].1, decorated[0].1);
}

#[test]
fn line_fingerprint_ignores_evaluated_template_values() {
    let script_a = r#"
::entry(count=1) {
`value is ${count}`
}
"#;
    let script_b = r#"
::entry(count=2) {
`value is ${count}`
}
"#;

    // Template literals are encoded structurally, so only the paragraph
    // parameter differs between the two stories, not the text line itself.
    let a = run_story(script_a);
    let b = run_story(script_b);

    assert_eq!(a.len(), 1);
    assert_eq!(b.len(), 1);
    assert_eq!(a[0].0, "value is 1");
    assert_eq!(b[0].0, "value is 2");
    assert_eq!(a[0].1, b[0].1);
}

#[test]
fn line_fingerprint_distinguishes_different_text() {
    let collected = run_story(
        r#"
::entry {
"first"
"second"
}
"#,
    );

    assert_eq!(collected.len(), 2);
    assert_ne!(collected[0].1, collected[1].1);
}

#[test]
fn identical_text_shares_the_same_fingerprint() {
    let collected = run_story(
        r#"
::entry {
"same"
"same"
}
"#,
    );

    assert_eq!(collected.len(), 2);
    assert_eq!(collected[0].1, collected[1].1);
}

#[test]
fn line_fingerprint_tracks_speaker_and_attributes() {
    let a = run_story(
        r#"
::entry {
"hello"
}
"#,
    );
    let b = run_story(
        r#"
::entry {
[少女] "hello"
}
"#,
    );
    let c = run_story(
        r#"
::entry {
#[cond("true")]
"hello"
}
"#,
    );

    assert_ne!(a[0].1, b[0].1);
    assert_ne!(a[0].1, c[0].1);
}
