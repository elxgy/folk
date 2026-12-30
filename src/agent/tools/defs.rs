use crate::json::Value;

pub(crate) fn bash_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("bash")),
            ("description".into(), Value::str("Run a bash command in the working directory. Returns stdout, stderr and the exit code. Oversized output is middle-truncated and saved in full to a file.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("command".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("The bash command to run.")),
                    ])),
                    ("timeout".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Timeout in seconds (optional).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("command")])),
            ])),
        ])),
    ])
}

pub(crate) fn plan_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("plan")),
            ("description".into(), Value::str("Replace the persistent todo/plan for this task. Steps are stored on disk and shown in the UI; only statuses and goals reach your context. Keep <= 12 steps; update statuses as you work.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("steps".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("id".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("goal".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("status".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("enum".into(), Value::arr(vec![
                                        Value::str("pending"),
                                        Value::str("in_progress"),
                                        Value::str("completed"),
                                    ])),
                                ])),
                            ])),
                        ])),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("steps")])),
            ])),
        ])),
    ])
}

pub(crate) fn delegate_tool_def() -> Value {
    let effort_schema = Value::obj(vec![
        ("type".into(), Value::str("string")),
        (
            "enum".into(),
            Value::arr(vec![
                Value::str("low"),
                Value::str("high"),
                Value::str("xhigh"),
            ]),
        ),
        (
            "description".into(),
            Value::str("Optional reasoning effort override for this subagent."),
        ),
    ]);
    let worktree_schema = Value::obj(vec![
        ("type".into(), Value::str("boolean")),
        (
            "description".into(),
            Value::str(
                "If true and in a git repo, isolate writer edits inside a detached git worktree.",
            ),
        ),
    ]);
    let task_item = Value::obj(vec![
        ("type".into(), Value::str("object")),
        (
            "properties".into(),
            Value::obj(vec![
                (
                    "role".into(),
                    Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        (
                            "description".into(),
                            Value::str("Role name from the agents.json role list."),
                        ),
                    ]),
                ),
                (
                    "task".into(),
                    Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        (
                            "description".into(),
                            Value::str("Self-contained task text for the subagent."),
                        ),
                    ]),
                ),
                ("effort".into(), effort_schema.clone()),
                ("worktree".into(), worktree_schema.clone()),
            ]),
        ),
        ("required".into(), Value::arr(vec![Value::str("task")])),
    ]);
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("delegate")),
            ("description".into(), Value::str("Run a bounded subtask (role + task) or a batch of up to 6 independent subtasks (tasks: [{role, task, effort?, worktree?}]) in fresh isolated contexts with bash, repo_map, and context_prune. Use proactively to keep main context lean (offload broad searches, multi-file audits, log/test triage, or independent parallel work). Tasks auto-schedule across free server slots while preserving the main thread's KV cache; replies return to you.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("role".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Single-task role name (scout, researcher, reviewer, planner, worker, oracle).")),
                    ])),
                    ("task".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Self-contained task text for a single subagent.")),
                    ])),
                    ("effort".into(), effort_schema),
                    ("worktree".into(), worktree_schema),
                    ("tasks".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("description".into(), Value::str("Optional parallel batch (1 to 6 subtasks; auto-scheduled across available server slots without saturating all slots).")),
                        ("items".into(), task_item),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub(crate) fn ask_oracle_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("ask_oracle")),
            ("description".into(), Value::str("Consult a larger read-only advisor model (via OpenCode CLI or configured HTTP endpoint). Use ONLY after investigating locally—when stuck on a bug, weighing a non-obvious design trade-off, or requesting a final review of a complex diff. Include what you already tried, exact errors, and relevant file paths.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("kind".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("debug"),
                            Value::str("design"),
                            Value::str("review"),
                            Value::str("question"),
                        ])),
                    ])),
                    ("question".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Focused problem statement including what you already checked and exact diagnostics.")),
                    ])),
                    ("files".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                        ("description".into(), Value::str("Up to 5 workspace-relative file paths to attach.")),
                    ])),
                    ("include_diff".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                        ("description".into(), Value::str("Attach current git diff (useful for review).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("kind"), Value::str("question")])),
            ])),
        ])),
    ])
}

pub(crate) fn ask_user_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("ask_user")),
            ("description".into(), Value::str("Ask the user a structured multiple-choice question to resolve a material ambiguity before proceeding. Keep options concise (2 to 4 choices).")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("header".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Short chip label (max 16 chars).")),
                    ])),
                    ("question".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Specific question for the user.")),
                    ])),
                    ("options".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("label".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                                ("description".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                            ])),
                            ("required".into(), Value::arr(vec![Value::str("label")])),
                        ])),
                    ])),
                    ("multi_select".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("question"), Value::str("options")])),
            ])),
        ])),
    ])
}

pub(crate) fn repo_map_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("repo_map")),
            ("description".into(), Value::str("Return a compact outline of workspace source files and top-level symbol definitions (line numbers + signatures). Faster and smaller than grepping.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("path".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional workspace-relative directory or file filter.")),
                    ])),
                    ("query".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional case-insensitive symbol or path substring filter.")),
                    ])),
                    ("max_files".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Max files to include (default 40, max 80).")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub(crate) fn context_prune_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("context_prune")),
            ("description".into(), Value::str("Inspect bulky earlier tool outputs in working context (call with no args), or replace selected outputs by id with concise findings + file paths so your context stays small.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("replacements".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![
                            ("type".into(), Value::str("object")),
                            ("properties".into(), Value::obj(vec![
                                ("id".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("description".into(), Value::str("Observation id returned by listing, e.g. obs-3.")),
                                ])),
                                ("summary".into(), Value::obj(vec![
                                    ("type".into(), Value::str("string")),
                                    ("description".into(), Value::str("Concise factual summary preserving exact paths, errors, and numbers (max 1200 chars).")),
                                ])),
                            ])),
                            ("required".into(), Value::arr(vec![Value::str("id"), Value::str("summary")])),
                        ])),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub fn widget_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("widget")),
            ("description".into(), Value::str("Manage the user's live UI widgets in Folk's right workspace panel. Live output is never added to model context. Before creating or editing any ui widget, call action \"schema\" (unless the Widget Design Sheet was already supplied in the prompt) to read the design direction, node catalog, SVG canvas spec, and recipes. Before changing an existing widget, inspect its registered definition and update that exact ID, supplying only fields that should change so all unspecified fields are preserved. Use create only for a new widget and pass replace_existing:false to reject an accidental ID collision. Inspect returns saved definitions without running providers or reading widget output. Kinds: ui (native, theme-aware layout — preferred for dashboards, gauges, monitors, weather, custom visuals), text (Markdown/code from file or inline content), list (legacy shell output), filetree (legacy). A ui widget takes exactly one of view (version-1 layout JSON object) or file (.json layout; workspace-relative for project widgets, or under ~/.folk/widgets/ as \".folk/widgets/<name>.json\" for global widgets), optional cmd (JSON-object data provider), and refresh_secs (0 = manual, 1..3600 = timed). Nodes: column, row (with optional weights/align), grid, surface, divider, spacer, repeat, text, metric, kv, badge, icon, gauge (arc/semi/ring with warn_at/danger_at thresholds), progress (single or multi-segment stacked bar), chart (line/area/bar/spark with bounds & unit), svg (native theme-aware vector canvas with var(--*) tokens & bindings), and button (refresh/compose/open_file/open_url). Scope defaults to project. Actions: schema, list, inspect, create, update, remove.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("action".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("schema"),
                            Value::str("list"),
                            Value::str("inspect"),
                            Value::str("create"),
                            Value::str("update"),
                            Value::str("remove"),
                        ])),
                        ("description".into(), Value::str("schema | list | inspect | create | update | remove")),
                    ])),
                    ("name".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("For inspect, update, or remove, use the exact ID returned by list or inspect. For create, use the new widget's display name. Lookup ignores case and punctuation.")),
                    ])),
                    ("new_name".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("update only: new display name when renaming.")),
                    ])),
                    ("replace_existing".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                        ("description".into(), Value::str("create only: pass false to return an error if the ID already exists. Omit to preserve legacy create behavior.")),
                    ])),
                    ("scope".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("project"),
                            Value::str("global"),
                        ])),
                        ("description".into(), Value::str("Widget visibility scope: project (default) or global.")),
                    ])),
                    ("kind".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("list"),
                            Value::str("text"),
                            Value::str("filetree"),
                            Value::str("ui"),
                        ])),
                    ])),
                    ("cmd".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("list: shell command; ui: optional data provider that prints a JSON object. The UI asks for per-command, per-workspace enablement before running it.")),
                    ])),
                    ("file".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("text: workspace file to display; ui: workspace-relative .json layout file.")),
                    ])),
                    ("view".into(), Value::obj(vec![
                        ("type".into(), Value::str("object")),
                        ("description".into(), Value::str("ui: inline version-1 layout object. Use exactly one of view or file. Use action schema for the node reference and examples.")),
                    ])),
                    ("refresh_secs".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("ui: provider refresh interval in seconds, 0 for manual refresh, or 1 to 3600 for timed refresh. Defaults to 0.")),
                    ])),
                    ("content".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("text: optional inline Markdown content when not backed by a file.")),
                    ])),
                    ("root".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("filetree (legacy): directory path.")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("action")])),
            ])),
        ])),
    ])
}

pub(crate) fn web_fetch_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("web_fetch")),
            ("description".into(), Value::str("Fetch one or up to 4 web pages, documentation URLs, PDFs, API JSON, or raw files over HTTP/HTTPS and return clean readable Markdown (stripping HTML scripts, styles, navs, and boilerplate). Prefer over curl/wget for reading docs, releases, issues, papers, and specs. Pass optional query to extract only the most relevant sections of long pages; full extracted content is spilled to disk when truncated.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("url".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("HTTP or HTTPS URL to fetch.")),
                    ])),
                    ("urls".into(), Value::obj(vec![
                        ("type".into(), Value::str("array")),
                        ("items".into(), Value::obj(vec![("type".into(), Value::str("string"))])),
                        ("description".into(), Value::str("Optional list of up to 4 URLs to fetch in parallel in one call.")),
                    ])),
                    ("query".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional focus keywords to rank and extract the most relevant sections on long pages.")),
                    ])),
                    ("max_chars".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Maximum characters to return (default 12000, range 1000..40000).")),
                    ])),
                    ("raw".into(), Value::obj(vec![
                        ("type".into(), Value::str("boolean")),
                        ("description".into(), Value::str("If true, return the raw response text without HTML-to-Markdown conversion.")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![])),
            ])),
        ])),
    ])
}

pub(crate) fn web_search_tool_def() -> Value {
    Value::obj(vec![
        ("type".into(), Value::str("function")),
        ("function".into(), Value::obj(vec![
            ("name".into(), Value::str("web_search")),
            ("description".into(), Value::str("Search the web for documentation, libraries, issues, error messages, news, and references using Folk's managed local SearXNG engine by default (or configured Brave/Tavily/Exa backend), returning ranked titles, URLs, and snippets. Follow up promising URLs with web_fetch.")),
            ("parameters".into(), Value::obj(vec![
                ("type".into(), Value::str("object")),
                ("properties".into(), Value::obj(vec![
                    ("query".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Search query.")),
                    ])),
                    ("max_results".into(), Value::obj(vec![
                        ("type".into(), Value::str("integer")),
                        ("description".into(), Value::str("Maximum results to return (default 8, max 15).")),
                    ])),
                    ("domain".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("description".into(), Value::str("Optional domain filter (e.g. docs.rs or github.com).")),
                    ])),
                    ("category".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("general"),
                            Value::str("it"),
                            Value::str("science"),
                            Value::str("news"),
                            Value::str("files"),
                        ])),
                        ("description".into(), Value::str("Optional SearXNG category focus (default general).")),
                    ])),
                    ("time_range".into(), Value::obj(vec![
                        ("type".into(), Value::str("string")),
                        ("enum".into(), Value::arr(vec![
                            Value::str("day"),
                            Value::str("month"),
                            Value::str("year"),
                        ])),
                        ("description".into(), Value::str("Optional SearXNG recency filter.")),
                    ])),
                ])),
                ("required".into(), Value::arr(vec![Value::str("query")])),
            ])),
        ])),
    ])
}
