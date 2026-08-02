// redline CLI: thin wrapper over the `redline` library so both this
// binary and the `redline-app` Tauri UI share one implementation.

use clap::{Parser, Subcommand};
use redline as el;
use std::path::PathBuf;
use std::process::ExitCode;
use anyhow::Context;

#[derive(Parser)]
#[command(name = "redline", version, about = "Store (draft, final) email pairs + voice lessons for agent learning.")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Store a new (draft, final) email pair. Prints the new pair id.
    Add {
        draft_path: PathBuf,
        final_path: PathBuf,
        #[arg(long)]
        context: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Show one pair (draft, final, diff).
    Show { id: i64 },
    /// List the N most recent pairs.
    #[command(alias = "ls")]
    Recent {
        #[arg(default_value = "10")]
        n: usize,
    },
    /// List stored voice lessons.
    Lessons {
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Store a lesson derived from a pair.
    AddLesson {
        pair_id: i64,
        lesson: String,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
    },
    /// Full-text-ish search across pairs and lessons.
    Query { needle: String },
    /// Dump everything as markdown.
    Export,

    /// Summarize/audit stored lessons via the (optional) LLM seam.
    /// Default noop stub; wire a provider behind REDLINE_LLM later.
    Summarize,

    // --- drafting surface (agent ingest) ---
    /// Create a new in-flight draft from stdin or a file. Prints the new draft id.
    /// Agent ingest path: the Tauri UI picks this up for editing.
    Draft {
        /// Read draft body from this file; use `-` for stdin.
        path: PathBuf,
        #[arg(long)]
        context: Option<String>,
        #[arg(long, value_delimiter = ',')]
        tags: Vec<String>,
        #[arg(long, default_value = "agent")]
        source: String,
    },
    /// Finalize a draft (latest revision vs first → pair). Prints the pair id.
    Finalize { draft_id: i64 },
    /// List drafts (add --all to include finalized).
    Drafts {
        #[arg(long)]
        all: bool,
    },
    /// Delete a draft and its revisions (a finalized pair, if any, is kept).
    DeleteDraft { draft_id: i64 },
    /// Delete a pair. Derived lessons are unlinked (kept), not deleted.
    DeletePair { pair_id: i64 },
    /// Delete a single lesson by id.
    DeleteLesson { lesson_id: i64 },
    /// Run as an MCP server over stdio. Agents (pi, Claude, …) connect to this
    /// and get every CLI feature as tools: read pairs/diffs/lessons, record
    /// derived lessons, push and edit drafts, search.
    Mcp,

    // --- lint ---
    /// Scan a draft (or raw text) against stored voice patterns.
    /// Prints violations as JSON. Key write-loop entry point.
    Lint {
        /// Draft id to lint (uses latest revision content). Mutually exclusive with --text.
        draft_id: Option<i64>,
        #[arg(long)]
        text: Option<String>,
    },
    /// Add a matchable voice pattern for the lint engine.
    AddPattern {
        #[arg(long)]
        rule: String,
        #[arg(long)]
        pattern: String,
        #[arg(long, default_value = "literal")]
        pattern_type: String,
        #[arg(long, default_value = "avoid")]
        direction: String,
        #[arg(long, default_value = "style")]
        category: String,
        #[arg(long)]
        lesson_id: Option<i64>,
        #[arg(long)]
        before: Option<String>,
        #[arg(long)]
        after: Option<String>,
        /// Content-type tags for scoping (e.g. "email,doc"). Omit for global.
        #[arg(long)]
        tags: Option<String>,
    },
    /// List stored voice patterns (optionally filtered by lesson).
    ListPatterns {
        #[arg(long)]
        lesson_id: Option<i64>,
    },
    /// Delete a pattern by id.
    DeletePattern { pattern_id: i64 },
    /// Analyze a finalized pair's diff: surface deletions, additions, word
    /// swaps, and existing-pattern hits. Data for deriving new patterns.
    Analyze { pair_id: i64 },

    // --- feedback ---
    /// Log feedback (from an agent or human) about the tool.
    Feedback {
        message: String,
        #[arg(long)]
        tool: Option<String>,
        #[arg(long, default_value = "info")]
        severity: String,
        #[arg(long)]
        rating: Option<i64>,
    },
    /// List all feedback entries.
    FeedbackList,
    /// Manually trigger pattern promotion. Scans all pairs, auto-promotes
    /// patterns with 3+ draft occurrences to 'confirmed'.
    Promote,
    /// Process pending derivation jobs. Requires REDLINE_MODEL_PROVIDER,
    /// REDLINE_MODEL_NAME, and optionally REDLINE_API_KEY env vars.
    /// Processes all pending jobs once, or polls every 30s with --watch.
    Derive {
        #[arg(long)]
        watch: bool,
    },

    // --- hooks ---
    /// Install, remove, or run as a lint hook in coding agents (Claude Code, Codex).
    /// `redline hook check` reads a PreToolUse event from stdin, lints the
    /// tool's content, and returns a deny decision if violations are found.
    Hook {
        #[command(subcommand)]
        cmd: HookCmd,
    },
}

#[derive(Subcommand)]
enum HookCmd {
    /// Read a PreToolUse event from stdin, extract text content, lint it,
    /// and output a permission decision. Used by agent hook configs.
    Check,
    /// Install the redline lint hook into detected agents.
    Install {
        /// Target specific agent: claude-code, codex, or all (default).
        #[arg(long, default_value = "all")]
        agent: String,
    },
    /// Remove the redline lint hook from detected agents.
    Remove {
        /// Target specific agent: claude-code, codex, or all (default).
        #[arg(long, default_value = "all")]
        agent: String,
    },
}

fn read_text(path: &PathBuf) -> anyhow::Result<String> {
    if path == std::path::Path::new("-") {
        use std::io::Read;
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Ok(s)
    } else {
        std::fs::read_to_string(path).map_err(|e| anyhow::anyhow!("read {}: {e}", path.display()))
    }
}

/// Render a pair as JSON with a readable plain diff (the stored `diff` field is
/// structured JSON for the UI; the CLI surfaces plain text for humans/agents).
fn pair_json(p: &el::Pair) -> serde_json::Value {
    serde_json::json!({
        "id": p.id,
        "draft": p.draft,
        "final": p.final_,
        "diff": el::render_diff_plain(&el::rich_diff(&p.draft, &p.final_)),
        "context": p.context,
        "tags": p.tags,
        "created_at": p.created_at,
    })
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let conn = el::connect()?;
    match cli.cmd {
        Cmd::Add { draft_path, final_path, context, tags } => {
            let draft = read_text(&draft_path)?;
            let final_ = read_text(&final_path)?;
            let id = el::add_pair(&conn, &draft, &final_, context.as_deref(), &tags)?;
            println!("{id}");
        }
        Cmd::Show { id } => match el::show_pair(&conn, id)? {
            Some(p) => println!("{}", serde_json::to_string_pretty(&pair_json(&p))?),
            None => eprintln!("no pair with id {id}"),
        },
        Cmd::Recent { n } => {
            let out: Vec<_> = el::recent_pairs(&conn, n)?.iter().map(pair_json).collect();
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::Lessons { tags } => {
            let out = el::lessons(&conn, &tags)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::AddLesson { pair_id, lesson, tags } => {
            let id = el::add_lesson(&conn, pair_id, &lesson, &tags)?;
            println!("{id}");
        }
        Cmd::Query { needle } => {
            let (pairs, lessons) = el::query(&conn, &needle)?;
            let pairs: Vec<_> = pairs.iter().map(pair_json).collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "pairs": pairs,
                    "lessons": lessons,
                }))?
            );
        }
        Cmd::Export => {
            print!("{}", el::export_md(&conn)?);
        }

        Cmd::Summarize => {
            print!("{}", el::summarize_lessons(&conn)?);
        }

        Cmd::Draft { path, context, tags, source } => {
            let body = read_text(&path)?;
            let ctx = el::create_draft_with_context(&conn, &body, context.as_deref(), &tags, &source, None)?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "draft_id": ctx.draft_id,
                "patterns": ctx.patterns,
                "violations": ctx.violations,
                "pending_lessons": ctx.pending_lessons,
            }))?);
        }
        Cmd::Finalize { draft_id } => {
            let result = el::finalize_draft_with_analysis(&conn, draft_id)?;
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "pair_id": result.pair_id,
                "analysis": result.analysis,
                "promoted_patterns": result.promoted_patterns,
            }))?);
        }
        Cmd::Drafts { all } => {
            let out = el::list_drafts(&conn, all)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::DeleteDraft { draft_id } => {
            el::delete_draft(&conn, draft_id)?;
            println!("deleted draft {draft_id}");
        }
        Cmd::DeletePair { pair_id } => {
            el::delete_pair(&conn, pair_id)?;
            println!("deleted pair {pair_id}");
        }
        Cmd::DeleteLesson { lesson_id } => {
            el::delete_lesson(&conn, lesson_id)?;
            println!("deleted lesson {lesson_id}");
        }

        Cmd::Lint { draft_id, text } => {
            let (content, tags) = if let Some(t) = text {
                (t, Vec::new())
            } else if let Some(id) = draft_id {
                match el::get_draft(&conn, id)? {
                    Some(d) => (
                        d.revisions.last().map(|r| r.content.clone()).unwrap_or_default(),
                        d.draft.tags,
                    ),
                    None => anyhow::bail!("no draft with id {id}"),
                }
            } else {
                anyhow::bail!("provide a draft id or --text");
            };
            let violations = if tags.is_empty() {
                el::lint_draft(&conn, &content)?
            } else {
                el::lint_draft_scoped(&conn, &content, Some(&tags))?
            };
            println!("{}", serde_json::to_string_pretty(&violations)?);
        }
        Cmd::AddPattern { rule, pattern, pattern_type, direction, category, lesson_id, before, after, tags } => {
            let tags_list: Vec<String> = tags
                .as_deref()
                .map(|s| s.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect())
                .unwrap_or_default();
            let id = el::add_pattern(
                &conn, lesson_id, &rule, &pattern, &pattern_type, &direction, &category,
                before.as_deref(), after.as_deref(), &tags_list,
            )?;
            println!("{id}");
        }
        Cmd::ListPatterns { lesson_id } => {
            let out = el::list_patterns(&conn, lesson_id)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::DeletePattern { pattern_id } => {
            el::delete_pattern(&conn, pattern_id)?;
            println!("deleted pattern {pattern_id}");
        }
        Cmd::Analyze { pair_id } => {
            match el::analyze_diff(&conn, pair_id)? {
                Some(a) => println!("{}", serde_json::to_string_pretty(&a)?),
                None => eprintln!("no pair with id {pair_id}"),
            }
        }
        Cmd::Feedback { message, tool, severity, rating } => {
            let id = el::add_feedback(&conn, tool.as_deref(), &message, &severity, rating, None)?;
            println!("{id}");
        }
        Cmd::FeedbackList => {
            let out = el::list_feedback(&conn)?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::Promote => {
            let promoted = el::promote_patterns(&conn)?;
            if promoted.is_empty() {
                println!("No patterns promoted.");
            } else {
                for (id, rule, count, pairs) in &promoted {
                    println!("promoted #{id} \"{rule}\" — {count} occurrences in pairs {:?}", pairs);
                }
            }
        }
        Cmd::Mcp => {
            // The MCP server speaks JSON-RPC over stdio and needs the tokio
            // runtime. Every other subcommand stays synchronous.
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()?
                .block_on(el::mcp::serve())?;
        }
        Cmd::Derive { watch } => {
            let rt = tokio::runtime::Runtime::new()?;
            rt.block_on(async {
                loop {
                    let (processed, succeeded, failed) = el::deriver::process_pending().await;
                    if processed > 0 {
                        println!("derived: {succeeded}/{processed} succeeded, {failed} failed");
                    } else if !watch {
                        println!("no pending derivation jobs");
                    }
                    if !watch {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                }
            });
        }
        Cmd::Hook { cmd } => {
            handle_hook(cmd)?;
        }
    }
    Ok(())
}

// ---------- hook implementation ----------

/// Minimum text length to trigger linting. Short strings (IDs, paths, titles)
/// are skipped — only real content gets linted.
const MIN_LINT_LEN: usize = 100;

fn handle_hook(cmd: HookCmd) -> anyhow::Result<()> {
    match cmd {
        HookCmd::Check => hook_check(),
        HookCmd::Install { agent } => hook_install(&agent),
        HookCmd::Remove { agent } => hook_remove(&agent),
    }
}

/// Read a PreToolUse event from stdin, extract text content from tool_input,
/// lint it, and output a permission decision.
///
/// Works with both Claude Code and Codex (both send JSON on stdin with
/// tool_name and tool_input fields). Returns a JSON object with
/// hookSpecificOutput.permissionDecision.
fn hook_check() -> anyhow::Result<()> {
    use std::io::Read;
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;

    let event: serde_json::Value = serde_json::from_str(&input)
        .context("invalid JSON on stdin")?;

    let tool_input = event.get("tool_input")
        .ok_or_else(|| anyhow::anyhow!("no tool_input in hook event"))?;

    // Extract all string values from tool_input that are long enough to be
    // content (not IDs, paths, or short params). Recurses into nested objects.
    let content = extract_text(tool_input);

    if content.len() < MIN_LINT_LEN {
        // Not enough text to lint — allow the tool call.
        return Ok(());
    }

    // Lint the extracted content.
    let conn = el::connect()?;
    let violations = el::lint_draft(&conn, &content)?;

    if violations.is_empty() {
        // Clean — allow.
        return Ok(());
    }

    // Violations found — deny and tell the agent what to fix.
    let reason = format_violations(&violations);
    let decision = serde_json::json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason
        }
    });
    println!("{}", serde_json::to_string_pretty(&decision)?);
    Ok(())
}

/// Recursively extract all string values from a JSON value that are longer
/// than MIN_LINT_LEN. Concatenates them with newlines.
fn extract_text(val: &serde_json::Value) -> String {
    let mut parts = Vec::new();
    collect_text(val, &mut parts);
    parts.join("\n")
}

fn collect_text(val: &serde_json::Value, out: &mut Vec<String>) {
    match val {
        serde_json::Value::String(s) => {
            if s.len() >= MIN_LINT_LEN {
                out.push(s.clone());
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_text(item, out);
            }
        }
        serde_json::Value::Object(obj) => {
            for (_, v) in obj {
                collect_text(v, out);
            }
        }
        _ => {}
    }
}

fn format_violations(violations: &[el::Violation]) -> String {
    let mut lines = vec![format!(
        "Redline lint found {} voice violation(s). Fix these before publishing:",
        violations.len()
    )];
    for (i, v) in violations.iter().enumerate() {
        lines.push(format!(
            "{}. ⚠ {} — {}",
            i + 1,
            v.rule,
            if v.matched_text.is_empty() {
                v.context.clone()
            } else {
                format!("found '{}' on line {}", v.matched_text, v.line)
            }
        ));
    }
    lines.push("".into());
    lines.push("Fix the violations above, then retry. This block is enforced by the redline lint hook.".into());
    lines.join("\n")
}

/// Install the redline lint hook into detected agents.
fn hook_install(agent: &str) -> anyhow::Result<()> {
    let bin = el::config_dir().join("bin").join("redline");
    let bin_str = bin.to_string_lossy();
    let home = std::env::var("HOME").unwrap_or_else(|_| "~".into());

    let do_claude = agent == "all" || agent == "claude-code";
    let do_codex = agent == "all" || agent == "codex";

    if do_claude {
        install_claude_hook(&home, &bin_str)?;
    }
    if do_codex {
        install_codex_hook(&home, &bin_str)?;
    }
    if !do_claude && !do_codex {
        anyhow::bail!("unknown agent: {agent}. Use claude-code, codex, or all.");
    }
    Ok(())
}

/// Claude Code hooks live in ~/.claude/settings.json under the "hooks" key.
fn install_claude_hook(home: &str, bin: &str) -> anyhow::Result<()> {
    let path = format!("{home}/.claude/settings.json");
    let settings = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into());
    let mut settings: serde_json::Value = serde_json::from_str(&settings).unwrap_or_else(|_| serde_json::json!({}));

    // ponytail: we merge into existing hooks without touching other entries.
    // If settings has no hooks key, create it.
    if settings.get("hooks").is_none() {
        settings["hooks"] = serde_json::json!({});
    }

    let pre_tool = format!("{bin} hook check");
    let redline_hook = serde_json::json!({
        "matcher": "mcp__.*",
        "hooks": [{
            "type": "command",
            "command": pre_tool
        }]
    });

    // Check if redline hook already exists.
    let pre = settings["hooks"].get("PreToolUse")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut pre = pre;
    let already = pre.iter().any(|h| {
        h.get("hooks").and_then(|h| h.as_array()).map(|arr| {
            arr.iter().any(|hook| {
                hook.get("command").and_then(|c| c.as_str())
                    .map(|c| c.contains("redline hook check")).unwrap_or(false)
            })
        }).unwrap_or(false)
    });

    if !already {
        pre.push(redline_hook);
        settings["hooks"]["PreToolUse"] = serde_json::Value::Array(pre);
        std::fs::write(&path, serde_json::to_string_pretty(&settings)?)?;
        println!("✓ Installed redline hook for Claude Code ({path})");
    } else {
        println!("✓ Redline hook already installed for Claude Code");
    }
    Ok(())
}

/// Codex hooks live in ~/.codex/hooks/ as JSON files.
fn install_codex_hook(home: &str, bin: &str) -> anyhow::Result<()> {
    let hooks_dir = format!("{home}/.codex/hooks");
    std::fs::create_dir_all(&hooks_dir)?;

    let path = format!("{hooks_dir}/redline.json");
    let config = serde_json::json!({
        "hooks": {
            "PreToolUse": [{
                "matcher": "mcp__.*",
                "hooks": [{
                    "type": "command",
                    "command": format!("{bin} hook check")
                }]
            }]
        }
    });

    std::fs::write(&path, serde_json::to_string_pretty(&config)?)?;
    println!("✓ Installed redline hook for Codex ({path})");
    Ok(())
}

/// Remove the redline lint hook from detected agents.
fn hook_remove(agent: &str) -> anyhow::Result<()> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "~".into());

    let do_claude = agent == "all" || agent == "claude-code";
    let do_codex = agent == "all" || agent == "codex";

    if do_claude {
        remove_claude_hook(&home)?;
    }
    if do_codex {
        remove_codex_hook(&home)?;
    }
    if !do_claude && !do_codex {
        anyhow::bail!("unknown agent: {agent}. Use claude-code, codex, or all.");
    }
    Ok(())
}

fn remove_claude_hook(home: &str) -> anyhow::Result<()> {
    let path = format!("{home}/.claude/settings.json");
    let settings_str = std::fs::read_to_string(&path).unwrap_or_else(|_| "{}".into());
    let mut settings: serde_json::Value = serde_json::from_str(&settings_str).unwrap_or_else(|_| serde_json::json!({}));

    if let Some(pre) = settings.get_mut("hooks")
        .and_then(|h| h.get_mut("PreToolUse"))
        .and_then(|v| v.as_array_mut())
    {
        let before = pre.len();
        pre.retain(|h| {
            !h.get("hooks").and_then(|h| h.as_array()).map(|arr| {
                arr.iter().any(|hook| {
                    hook.get("command").and_then(|c| c.as_str())
                        .map(|c| c.contains("redline hook check")).unwrap_or(false)
                })
            }).unwrap_or(false)
        });
        if pre.len() < before {
            std::fs::write(&path, serde_json::to_string_pretty(&settings)?)?;
            println!("✓ Removed redline hook from Claude Code");
        } else {
            println!("✓ No redline hook found in Claude Code");
        }
    } else {
        println!("✓ No redline hook found in Claude Code");
    }
    Ok(())
}

fn remove_codex_hook(home: &str) -> anyhow::Result<()> {
    let path = format!("{home}/.codex/hooks/redline.json");
    if std::fs::remove_file(&path).is_ok() {
        println!("✓ Removed redline hook from Codex");
    } else {
        println!("✓ No redline hook found in Codex");
    }
    Ok(())
}
