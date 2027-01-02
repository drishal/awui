//! The view models every native client draws (`src/web`'s pure modules ported): the chat fold, turns, sessions, work, PRs, races.
//! This crate owns no drawing or presentation state; clients choose how to render it.

#![forbid(unsafe_code)]

pub mod assist;
pub mod vim;
pub mod app_update;
pub mod attention;
pub mod fallback;
pub mod harness_status;
pub mod sidebar_layout;
pub mod status_place;
pub mod pane_widths;
pub mod arrivals;
pub mod resume_command;
pub mod selection_mode;
pub mod palette;
pub mod mcp_inventory;
pub mod sidebar_nav;
pub mod sessions;
pub mod export;
pub mod open_chats;
pub mod tabs;
pub mod tab_order;
pub mod team;
pub mod tui_tasks;
pub mod themes;
pub mod room_state;
pub mod room_mentions;
pub mod starter_team;
pub mod computers;
pub mod chat_actions;
pub mod session_selection;
pub mod session_preview;
pub mod handoff;
pub mod config_summary;
pub mod document_reader;
pub mod breakdown;
pub mod dashboard;
pub mod context_panel;
pub mod start_screen;
pub mod unified_navigation;
pub mod sticky_prompt;
pub mod turn_markdown;
pub mod rotation;
pub mod shortcuts;
pub mod voice;
pub mod read_aloud;
pub mod approval;
pub mod approval_consequence;
pub mod approval_fold;
pub mod notice_name;
pub mod questions;
pub mod indicator;
pub mod hold;
pub mod model_prefs;
pub mod waterfall;
pub mod github;
pub mod fold;
pub mod model;
pub mod session;
pub mod settings;
pub mod agent_status;
pub mod lineups;
pub mod recent_view;
pub mod session_state;
pub mod sidebar_filter;
pub mod plain_title;
pub mod session_groups;
pub mod json_tree;
pub mod list_continue;
pub mod status_stack;
pub mod rendered_page;
pub mod todo_tree;
pub mod stream_tail;
pub mod script_output;
pub mod eval_output;
pub mod prompt_blanks;
pub mod output_facts;
pub mod progress;
pub mod tool_body_words;
pub mod diff_words;
pub mod harness_policy;
pub mod harness_colors;
pub mod tool_style;
pub mod todo_entries;
pub mod tool_row;
pub mod tool_kinds;
pub mod job_progress;
pub mod jobs;
pub mod subagent_words;
pub mod delegated_tasks;
pub mod prompt_history;
pub mod prompt_parts;
pub mod strings;
pub mod highlight;
pub mod words;
pub mod pr;
pub mod project_config;
pub mod compare_runs;
pub mod race;
pub mod review;
pub mod atui_git;
pub mod atui_review;
pub mod token_estimate;
pub mod limit_words;
pub mod usage;
pub mod forecast;
pub mod heatmap;
pub mod chapters;
pub mod code_blocks;
pub mod markdown;
pub mod cold_resume;

pub mod paste_ranges;
pub mod composer_fold;
pub mod draft_segments;
pub mod draft_history;
pub mod draft_images;
pub mod draft_chips;
pub mod image_tags;
pub mod images;
pub mod view_slide;
pub mod stash;
pub mod file_drop;
pub mod prompt_link;
pub mod link_text;
pub mod chat_link;
pub mod commands;
pub mod model_frontier;
pub mod model_rows;
pub mod model_search;
pub mod model_label;
pub mod model_capabilities;
pub mod settings_search;

pub mod header_identity;
pub mod header_order;
pub mod agent_order;
pub mod setup;
pub mod turn_spy;
pub mod turn_time;
pub mod turns;
pub mod working_phase;
pub mod toast_stack;
pub mod preview;
pub mod preview_line;
pub mod file_facts;
pub mod effort_assess;
pub use pr::{
    PrDraftError, PrDraftResult, PrDraftView, PrRepairCheck, PrRepairView, PrTourFileView, PrTourPile, PrTourPileView, PrTourView, PrWatchAction,
    PR_STACK_GUIDANCE, PrStackLayerView, PrStackView, PrWatchView,
};
pub mod work;
pub mod launch_draft;
pub mod role_draft;
pub mod side;
pub mod find;

pub mod context_tone;
pub mod sparkline;

pub mod context_swatch;

pub mod context_insight;

pub mod hero_grid;

pub mod terminal_state;


pub mod project_path;

pub mod overview_events;
pub mod sidebar_view;
pub mod project_badge;
pub mod project_icons;

pub mod worktree_seed;

pub mod instance_draft;

pub mod acp_agent_rows;

pub mod acp_add_flow;
pub mod work_recap;

pub mod git_words;
pub mod github_words;
pub mod limit_stop;
pub mod model_policy;
pub mod chat_width;
pub mod worker_plan;
pub mod orchestration_card;
pub mod interaction_form;
pub mod island;
pub mod routine_schedule;
pub mod acp_command;
pub mod acp_presets;
pub mod theme_scheme;
pub mod unified_diff;
pub mod terminal_limits;
pub mod desktop;
pub mod qr;
pub mod suggestion;

pub mod memory_view;
