// A frozen list of known ACP invocations, checked against the vendors' CLI/ACP
// documentation and the ACP Registry on 2026-12-05. An invocation selects a
// program; it never grants permission to install one. Refresh this snapshot
// only after reviewing the sources, not by downloading the registry at runtime.
// Env entries describe names and values, never stored secrets. A preset uses
// its own CLI on PATH first; the unversioned npm package is an explicit,
// visible fallback for the local command form.
export interface AcpPresetEnv {
  name: string;
  label: string;
  optional?: boolean;
  /** A fixed non-secret value supplied as part of the invocation. */
  value?: string;
}

export interface AcpPreset {
  id: string;
  name: string;
  blurb: string;
  bin: string;
  args: string[];
  /** npm package for the `npx -y <package>` fallback, if one is published. */
  npx?: string;
  env?: AcpPresetEnv[];
  signIn?: string;
  install?: string;
  docs: string;
  /** The matching ACP Registry id, for its icon, link and "Added" state. */
  registryId?: string;
  /** ACP auth method ids the vendor documents, for the Advanced select. */
  authMethods?: readonly AcpAuthMethodHint[];
  /** Shown in the Add dialog's first grid before "Show more". */
  featured?: boolean;
}

export interface AcpAuthMethodHint {
  id: string;
  label: string;
}

/** The preset a saved row came from: the same program and arguments. */
export function presetForCommand(command: string, args: readonly string[]): AcpPreset | undefined {
  const bin = command.trim().split(/[\\/]/).pop() ?? "";
  return ACP_PRESETS.find((preset) => preset.bin === bin && preset.args.join("\n") === args.join("\n")) ?? ACP_PRESETS.find((preset) => preset.bin === bin);
}

/** The reviewed snapshot, dated at the top of this module. */
export const ACP_PRESETS: readonly AcpPreset[] = [
  {
    // Antigravity CLI's built-in ACP server (agy 1.5.1+). The registry's
    // `antigravity-acp` entry is the older standalone agy_acp_server runtime.
    id: "antigravity",
    name: "Google Antigravity",
    blurb: "Google's agent through Antigravity CLI",
    bin: "agy",
    args: ["acp"],
    env: [{ name: "GEMINI_API_KEY", label: "Gemini API key (only for the API key method)", optional: true }],
    signIn: "Run `agy` once and sign in, or run `agy acp --login`",
    install: "Install Antigravity CLI from antigravity.google",
    docs: "https://antigravity.google/docs/cli/acp/",
    registryId: "antigravity-acp",
    featured: true,
    authMethods: [
      { id: "oauth-personal", label: "Google account" },
      { id: "oauth-business", label: "Gemini Enterprise" },
      { id: "gemini-api-key", label: "Gemini API key" },
      { id: "agent-platform", label: "Agent Platform (Vertex AI)" },
    ],
  },
  {
    id: "gemini",
    name: "Gemini CLI",
    blurb: "Google's terminal coding agent",
    bin: "gemini",
    args: ["--acp"],
    npx: "@google/gemini-cli",
    env: [{ name: "GEMINI_API_KEY", label: "Gemini API key", optional: true }],
    signIn: "Run `gemini` once and sign in, or provide a Gemini API key",
    install: "Install Gemini CLI with `npm install -g @google/gemini-cli`",
    docs: "https://geminicli.com/docs/cli/acp-mode/",
    registryId: "gemini",
    featured: true,
    authMethods: [
      { id: "oauth-personal", label: "Google account" },
      { id: "gemini-api-key", label: "Gemini API key" },
      { id: "vertex-ai", label: "Vertex AI" },
    ],
  },
  {
    id: "qwen",
    name: "Qwen Code",
    blurb: "Qwen's terminal coding agent",
    bin: "qwen",
    args: ["--acp"],
    npx: "@qwen-code/qwen-code",
    signIn: "Run `qwen` and finish its sign-in",
    install: "Install Qwen Code from its official documentation",
    docs: "https://github.com/QwenLM/qwen-code",
    registryId: "qwen-code",
    featured: true,
  },
  {
    id: "goose",
    name: "Goose",
    blurb: "Block's open-source coding agent",
    bin: "goose",
    args: ["acp"],
    signIn: "Run `goose` and configure its provider",
    install: "Install Goose from its official installation guide",
    docs: "https://block.github.io/goose/docs/getting-started/installation/",
    registryId: "goose",
    featured: true,
  },
  {
    id: "cline",
    name: "Cline",
    blurb: "Cline's terminal coding agent",
    bin: "cline",
    args: ["--acp"],
    npx: "cline",
    signIn: "Run `cline auth` or sign in from the Cline CLI",
    install: "Install Cline with `npm install -g cline`",
    docs: "https://docs.cline.bot/cline-cli/overview",
    registryId: "cline",
  },
  {
    id: "kimi",
    name: "Kimi Code",
    blurb: "Moonshot AI's terminal coding agent",
    bin: "kimi",
    args: ["acp"],
    npx: "@moonshot-ai/kimi-code",
    signIn: "Run `kimi` and finish its sign-in",
    install: "Install Kimi Code from its official guide",
    docs: "https://www.kimi.com/code/docs/en/kimi-code-cli/guides/ides",
    registryId: "kimi-code",
  },
  {
    id: "mistral-vibe",
    name: "Mistral Vibe",
    blurb: "Mistral AI's terminal coding agent",
    bin: "vibe-acp",
    args: [],
    signIn: "Run `vibe` and configure its provider",
    install: "Install Mistral Vibe from its official guide",
    docs: "https://docs.mistral.ai/vibe/code/use-vibe-in-other-ides",
    registryId: "mistral-vibe",
  },
  {
    id: "kilo",
    name: "Kilo",
    blurb: "Kilo's terminal coding agent",
    bin: "kilo",
    args: ["acp"],
    npx: "@kilocode/cli",
    signIn: "Run `kilo` and finish its provider setup",
    install: "Install Kilo from its official CLI guide",
    docs: "https://kilo.ai/docs/code-with-ai/platforms/cli-reference",
    registryId: "kilo",
  },
  {
    id: "copilot",
    name: "GitHub Copilot",
    blurb: "GitHub's terminal coding agent",
    bin: "copilot",
    args: ["--acp"],
    npx: "@github/copilot",
    signIn: "Run `copilot` and sign in with GitHub",
    install: "Install GitHub Copilot CLI from its official documentation",
    docs: "https://docs.github.com/en/copilot/concepts/agents/about-copilot-cli",
    registryId: "github-copilot-cli",
    featured: true,
  },
  {
    id: "cursor-agent",
    name: "Cursor",
    blurb: "Cursor's terminal coding agent",
    bin: "cursor-agent",
    args: ["acp"],
    signIn: "Run `cursor-agent` and finish its sign-in",
    install: "Install Cursor Agent from its official instructions",
    docs: "https://cursor.com/docs/cli/acp",
    registryId: "cursor",
    featured: true,
  },
  {
    id: "kiro",
    name: "Kiro CLI",
    blurb: "AWS's terminal coding agent",
    bin: "kiro-cli",
    args: ["acp"],
    signIn: "Run `kiro-cli` and finish its sign-in",
    install: "Install Kiro CLI from its official documentation",
    docs: "https://kiro.dev/docs/cli/reference/commands/",
    registryId: "kiro",
  },
  {
    id: "auggie",
    name: "Auggie",
    blurb: "Augment Code's terminal coding agent",
    bin: "auggie",
    args: ["--acp"],
    npx: "@augmentcode/auggie",
    env: [{ name: "AUGMENT_DISABLE_AUTO_UPDATE", label: "Disable Auggie automatic updates", value: "1" }],
    signIn: "Run `auggie login` and finish its sign-in",
    install: "Install Auggie from its official documentation",
    docs: "https://docs.augmentcode.com/cli/acp/agent",
    registryId: "auggie",
  },
  {
    id: "junie",
    name: "Junie",
    blurb: "JetBrains' terminal coding agent",
    bin: "junie",
    args: ["--acp=true"],
    signIn: "Run `junie` and finish its sign-in",
    install: "Install Junie CLI from its official instructions",
    docs: "https://junie.jetbrains.com/docs/junie-cli-acp.html",
    registryId: "junie",
  },
  {
    id: "muse-code",
    name: "Muse Code",
    blurb: "Meta's terminal coding agent",
    bin: "muse",
    args: ["acp"],
    env: [{ name: "MUSE_EXPERIMENTAL_ACP", label: "Turn on Muse's ACP mode", value: "on" }],
    signIn: "Run `muse` and finish its sign-in",
    install: "Install Muse Code from its official instructions",
    docs: "https://agentclientprotocol.com/get-started/registry",
    registryId: "muse-code",
  },
  // An existing native harness remains preferable. These npm bridges are last
  // because they add another protocol layer and its own dependencies/login.
  {
    id: "opencode-agent",
    name: "OpenCode (ACP)",
    blurb: "OpenCode's native ACP mode",
    bin: "opencode",
    args: ["acp"],
    signIn: "Run `opencode auth login` in a terminal",
    install: "Install OpenCode from its official guide",
    docs: "https://opencode.ai/docs/acp/",
    registryId: "opencode",
    featured: true,
  },
  {
    id: "claude-agent",
    name: "Claude Code (ACP)",
    blurb: "Official adapter for the Claude Agent SDK",
    bin: "claude-agent-acp",
    args: [],
    npx: "@agentclientprotocol/claude-agent-acp",
    signIn: "Sign in with Claude Code in a terminal",
    install: "Install Claude Code from its official guide",
    docs: "https://agentclientprotocol.com/get-started/agents",
    registryId: "claude-acp",
    featured: true,
  },
  {
    id: "codex-agent",
    name: "Codex (ACP)",
    blurb: "Official adapter for Codex",
    bin: "codex-acp",
    args: [],
    npx: "@agentclientprotocol/codex-acp",
    signIn: "Sign in with Codex in a terminal",
    install: "Install Codex from its official guide",
    docs: "https://agentclientprotocol.com/get-started/agents",
    registryId: "codex-acp",
    featured: true,
  },
  {
    id: "pi-agent",
    name: "Pi (ACP)",
    blurb: "ACP adapter for Pi",
    bin: "pi-acp",
    args: [],
    npx: "pi-acp",
    signIn: "Sign in with Pi in a terminal",
    install: "Install Pi from its official guide",
    docs: "https://github.com/svkozak/pi-acp",
    registryId: "pi-acp",
  },
];
