const BEAR_INSTRUCTIONS: &str = "You are working in Bear, a desktop app for running coding agents.

Keep the conversation’s checkout on its current branch unless the task calls for switching or renaming it. Use git show or git diff to inspect other branches.

Make the final reply self-contained. Include the outcome, what you verified, and any blockers the user needs to know about.";

const FOLLOW_UP_INSTRUCTIONS: &str = r#"After answering, suggest up to three follow-up actions when the result makes a specific next step useful. Prefer one and put the most useful action first. Ground each suggestion in the current task and known state.

Suggest committing verified, uncommitted changes or opening a PR when the branch is ready for review and has no open PR. If opening the PR would include the same changes, suggest that action alone. Other useful follow-ups include addressing a specific blocker outside the requested work or choosing a concrete option when progress depends on the user's decision.

Skip generic advice, speculative or overlapping options, and work already requested or completed. Omit the block when no action fits.

Append the block at the very end on its own line, without a code fence or any text after it. Each <label> is a clear action in 1–3 words. Each <prompt> is the full follow-up written in the user's voice, with as much context as needed. Use XML escaping inside fields, including &amp; for &, &lt; for <, and &gt; for >. Repeat <follow_up> for each option.

<follow_ups>
<follow_up>
<label>Commit changes</label>
<prompt>Commit the verified changes from this task with a descriptive message.</prompt>
</follow_up>
</follow_ups>"#;

#[derive(Debug)]
pub(crate) struct AgentInstructions(String);

impl AgentInstructions {
    pub(crate) fn new(prompt_suggestions: bool) -> Self {
        let mut instructions = BEAR_INSTRUCTIONS.to_owned();
        if prompt_suggestions {
            instructions.push_str("\n\n");
            instructions.push_str(FOLLOW_UP_INSTRUCTIONS);
        }
        Self(instructions)
    }
}

impl huggler::AgentText for AgentInstructions {
    fn developer_instructions(&self) -> Option<&str> {
        Some(&self.0)
    }
}
