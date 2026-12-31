//! Knows the AI tools people run, and finds them in the list of programs.

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Works in a terminal. Several can be open.
    Agent,
    /// A normal app with a window.
    App,
    /// Runs models on this laptop.
    Local,
}

/// One AI tool that is running now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ai {
    pub name: String,
    pub kind: Kind,
    pub sessions: u32,
    /// Percent of the whole processor.
    pub cpu: u8,
    pub memory_mb: u64,
    pub models: Vec<String>,
}

struct Tool {
    name: &'static str,
    kind: Kind,
    /// Program names, in lower case and without `.exe`.
    programs: &'static [&'static str],
    /// For tools started through Node or Python: a part of the script's path.
    script: Option<&'static str>,
}

const fn tool(
    name: &'static str,
    kind: Kind,
    programs: &'static [&'static str],
    script: Option<&'static str>,
) -> Tool {
    Tool { name, kind, programs, script }
}

const CLAUDE_APP: &str = "Claude";

#[rustfmt::skip]
const TOOLS: &[Tool] = &[
    tool("Claude Code", Kind::Agent, &["claude"], Some("claude-code")),
    tool("Codex", Kind::Agent, &["codex"], Some("@openai/codex")),
    tool("Gemini CLI", Kind::Agent, &["gemini"], Some("gemini-cli")),
    tool("GitHub Copilot CLI", Kind::Agent, &["copilot"], Some("@github/copilot")),
    tool("OpenCode", Kind::Agent, &["opencode"], Some("opencode-ai")),
    tool("Qwen Code", Kind::Agent, &["qwen"], Some("qwen-code")),
    tool("Aider", Kind::Agent, &["aider"], Some("aider")),
    tool("Goose", Kind::Agent, &["goose", "goosed"], None),
    tool("Amp", Kind::Agent, &["amp"], Some("@sourcegraph/amp")),
    tool("Crush", Kind::Agent, &["crush"], Some("@charmland/crush")),
    tool("Cursor Agent", Kind::Agent, &["cursor-agent"], Some("cursor-agent")),
    tool(CLAUDE_APP, Kind::App, &["claude-desktop"], None),
    tool("ChatGPT", Kind::App, &["chatgpt"], None),
    tool("Cursor", Kind::App, &["cursor"], None),
    tool("Windsurf", Kind::App, &["windsurf"], None),
    tool("Antigravity", Kind::App, &["antigravity"], None),
    tool("Kiro", Kind::App, &["kiro"], None),
    tool("Ollama", Kind::Local, &["ollama", "ollama app", "ollama-runner"], None),
    tool("LM Studio", Kind::Local, &["lm studio", "lm-studio", "lmstudio"], None),
    tool("llama.cpp", Kind::Local, &["llama-server", "llama-cli"], None),
    tool("vLLM", Kind::Local, &["vllm"], Some("vllm")),
    tool("MLX", Kind::Local, &["mlx_lm.server", "mlx_lm.generate", "mlx_lm.chat"], Some("mlx_lm")),
    tool("Jan", Kind::Local, &["jan"], None),
    tool("GPT4All", Kind::Local, &["gpt4all"], None),
    tool("KoboldCpp", Kind::Local, &["koboldcpp"], Some("koboldcpp")),
];

/// One running program, as the system describes it.
#[derive(Debug, Clone, Default)]
pub struct Program {
    pub id: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub path: String,
    pub args: Vec<String>,
    /// Percent of the whole processor.
    pub cpu: f32,
    pub memory: u64,
}

/// The last part of a path from any system, in lower case and without `.exe`.
fn stem(path: &str) -> String {
    let last = path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
    last.strip_suffix(".exe").map(str::to_owned).unwrap_or(last)
}

fn runs_scripts(program: &str) -> bool {
    matches!(program, "node" | "bun" | "deno" | "uv") || program.starts_with("python")
}

fn identify(p: &Program) -> Option<&'static Tool> {
    let name = stem(&p.name);
    // The Claude desktop app shares its program name with Claude Code.
    if name == "claude" && ["AnthropicClaude", "WindowsApps", "Claude.app"].iter().any(|d| p.path.contains(d))
    {
        return TOOLS.iter().find(|t| t.name == CLAUDE_APP);
    }
    let path = stem(&p.path);
    let named = |n: &String| TOOLS.iter().find(|t| t.programs.contains(&n.as_str()));
    named(&name).or_else(|| named(&path)).or_else(|| {
        if !runs_scripts(&path) && !runs_scripts(&name) {
            return None;
        }
        // The script comes first, after options such as `-m`.
        let script = p.args.iter().skip(1).find(|a| !a.starts_with('-'))?;
        named(&stem(script)).or_else(|| {
            TOOLS.iter().find(|t| t.script.is_some_and(|s| script.replace('\\', "/").contains(s)))
        })
    })
}

/// The model named on the command line, such as `--model opus` or `-m qwen3.gguf`.
fn model(args: &[String]) -> Option<String> {
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        let value = match arg.as_str() {
            "--model" | "-m" => args.next()?.as_str(),
            _ => match arg.strip_prefix("--model=") {
                Some(v) => v,
                None => continue,
            },
        };
        let last = value.rsplit(['/', '\\']).next()?.trim_end_matches(".gguf");
        // `python -m module` is not a model, and neither is a long prompt.
        let plausible = !last.is_empty() && last.len() <= 60 && !last.contains(char::is_whitespace);
        return plausible.then(|| last.to_owned());
    }
    None
}

/// Groups programs into tools, in the order of the list above.
pub fn find(programs: &[Program]) -> Vec<Ai> {
    let known: BTreeMap<u32, (&Program, &Tool)> =
        programs.iter().filter_map(|p| Some((p.id, (p, identify(p)?)))).collect();
    TOOLS
        .iter()
        .filter_map(|tool| {
            let mine: Vec<_> = known.values().filter(|(_, t)| t.name == tool.name).map(|(p, _)| *p).collect();
            if mine.is_empty() {
                return None;
            }
            // A helper started by the same tool is not another session.
            let helper = |p: &&Program| {
                p.parent.and_then(|id| known.get(&id)).is_some_and(|(_, parent)| parent.name == tool.name)
            };
            let mut models: Vec<_> = mine
                .iter()
                .filter(|p| !runs_scripts(&stem(&p.path)))
                .filter_map(|p| model(&p.args))
                .collect();
            models.sort();
            models.dedup();
            Some(Ai {
                name: tool.name.into(),
                kind: tool.kind,
                sessions: mine.iter().filter(|p| !helper(p)).count().max(1) as u32,
                cpu: mine.iter().map(|p| p.cpu).sum::<f32>().round().clamp(0.0, 100.0) as u8,
                memory_mb: mine.iter().map(|p| p.memory).sum::<u64>() / 1_000_000,
                models,
            })
        })
        .collect()
}

/// Models that a local server says are loaded. It only ever talks to this laptop.
pub mod server {
    use serde_json::Value;
    use std::{
        io::{Read, Write},
        net::{Ipv4Addr, SocketAddr, TcpStream},
        time::Duration,
    };

    const TIMEOUT: Duration = Duration::from_millis(300);
    const LONGEST: u64 = 1 << 20;

    fn get(port: u16, path: &str) -> Option<Value> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut stream = TcpStream::connect_timeout(&address, TIMEOUT).ok()?;
        stream.set_read_timeout(Some(TIMEOUT)).ok()?;
        stream.set_write_timeout(Some(TIMEOUT)).ok()?;
        let request = format!("GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n");
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = String::new();
        stream.take(LONGEST).read_to_string(&mut answer).ok()?;
        serde_json::from_str(answer.split_once("\r\n\r\n")?.1).ok()
    }

    fn names(list: Option<&Value>, key: &str, wanted: impl Fn(&Value) -> bool) -> Vec<String> {
        list.and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|m| wanted(m))
            .filter_map(|m| m.get(key)?.as_str().map(str::to_owned))
            .collect()
    }

    pub fn loaded(tool: &str) -> Vec<String> {
        match tool {
            "Ollama" => ollama(11434),
            "LM Studio" => lm_studio(1234),
            _ => Vec::new(),
        }
    }

    pub(super) fn ollama(port: u16) -> Vec<String> {
        get(port, "/api/ps").map(|v| names(v.get("models"), "name", |_| true)).unwrap_or_default()
    }

    pub(super) fn lm_studio(port: u16) -> Vec<String> {
        let loaded = |m: &Value| m.get("state").and_then(Value::as_str) == Some("loaded");
        get(port, "/api/v0/models").map(|v| names(v.get("data"), "id", loaded)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn program(id: u32, parent: u32, name: &str, path: &str, args: &str) -> Program {
        Program {
            id,
            parent: Some(parent),
            name: name.into(),
            path: path.into(),
            args: args.split_whitespace().map(str::to_owned).collect(),
            cpu: 1.5,
            memory: 200_000_000,
        }
    }

    fn name_of(name: &str, path: &str, args: &str) -> Option<&'static str> {
        identify(&program(1, 0, name, path, args)).map(|t| t.name)
    }

    #[test]
    fn recognises_tools_on_every_system() {
        for (name, path, args, wanted) in [
            // The real program behind `claude` is named after its version.
            ("claude", "/home/me/.local/share/claude/versions/2.1.0", "claude", "Claude Code"),
            ("claude.exe", r"C:\Users\me\.local\bin\claude.exe", "claude", "Claude Code"),
            ("claude.exe", r"C:\Users\me\AppData\Local\AnthropicClaude\claude.exe", "", "Claude"),
            ("Claude", "/Applications/Claude.app/Contents/MacOS/Claude", "", "Claude"),
            ("node", "/usr/bin/node", "node /usr/bin/gemini", "Gemini CLI"),
            (
                "node",
                "/usr/bin/node",
                "node --x /lib/node_modules/@google/gemini-cli/dist/index.js",
                "Gemini CLI",
            ),
            (
                "node.exe",
                r"C:\node\node.exe",
                r"node C:\npm\node_modules\@openai\codex\bin\codex.js",
                "Codex",
            ),
            ("python3.12", "/usr/bin/python3.12", "python /home/me/.local/bin/aider", "Aider"),
            ("Cursor.exe", r"C:\Programs\cursor\Cursor.exe", "", "Cursor"),
            ("LM Studio", "/Applications/LM Studio.app/Contents/MacOS/LM Studio", "", "LM Studio"),
            ("ollama", "/usr/local/bin/ollama", "ollama serve", "Ollama"),
        ] {
            assert_eq!(name_of(name, path, args), Some(wanted), "{name} {path} {args}");
        }
    }

    #[test]
    fn ignores_programs_that_only_look_similar() {
        for (name, path, args) in [
            ("catcursor", "/x/catcursor", "catcursor"),
            ("bash", "/bin/bash", "bash -c claude"),
            ("vim", "/usr/bin/vim", "vim claude"),
            ("node", "/usr/bin/node", "node server.js"),
            ("example", "/usr/bin/example", ""),
        ] {
            assert_eq!(name_of(name, path, args), None, "{name}");
        }
    }

    #[test]
    fn helpers_are_not_sessions() {
        let list = [
            program(10, 1, "claude", "", "claude --model opus"),
            program(11, 10, "claude", "", "claude"),
            program(20, 1, "claude", "", "claude"),
            program(30, 1, "ollama", "", "ollama serve"),
        ];
        let found = find(&list);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].name.as_str(), found[0].sessions), ("Claude Code", 2));
        assert_eq!((found[0].cpu, found[0].memory_mb), (5, 600));
        assert_eq!(found[0].models, ["opus"]);
        assert_eq!(found[1].kind, Kind::Local);
    }

    #[test]
    fn reads_the_model_from_the_command_line() {
        let of = |line: &str| model(&line.split(' ').map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(of("claude --model sonnet").as_deref(), Some("sonnet"));
        assert_eq!(of("codex --model=gpt-x").as_deref(), Some("gpt-x"));
        assert_eq!(of("llama-server -m /models/qwen3-8b.gguf").as_deref(), Some("qwen3-8b"));
        assert_eq!(of("claude"), None);
        assert_eq!(of("claude --model"), None);
    }

    /// Answers one request with `body`, the way a local model server does.
    fn serve(body: &'static str) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 512]);
            let _ = write!(stream, "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}");
        });
        port
    }

    #[test]
    fn asks_local_servers_which_models_are_loaded() {
        let port = serve(r#"{"models":[{"name":"llama3.2:3b","size":1},{"name":"qwen3:8b"}]}"#);
        assert_eq!(server::ollama(port), ["llama3.2:3b", "qwen3:8b"]);
        let port = serve(r#"{"data":[{"id":"a","state":"loaded"},{"id":"b","state":"not-loaded"}]}"#);
        assert_eq!(server::lm_studio(port), ["a"]);
        assert!(server::ollama(serve("not json")).is_empty());
        assert!(server::ollama(1).is_empty(), "nothing is listening there");
    }
}
