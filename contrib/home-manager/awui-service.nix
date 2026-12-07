{ config, lib, pkgs, ... }:

with lib;

# Optional autostart for awui as a systemd user service, managed
# declaratively by home-manager. Build the app first (`npm ci && npm run build`
# in appDir); after pulling, rebuild and restart the unit. The Rust server is
# one binary, so it needs no checkout: set `command` to its executable and the
# unit runs that instead of Node.
#            Status:     systemctl --user status awui
#            Logs:       journalctl --user -u awui -n 20
#            Restart:    systemctl --user restart awui
#            Uninstall:  set services.awui.enable = false (or remove the import) and rebuild.
#
# The mesh (peers on your own machines) can be declared here too, exactly as
# the NixOS module (../nixos/awui.nix) declares it; the rendered mesh block
# lands in ~/.config/awui/config.yml. Leave mesh and extraConfig empty to keep
# managing that file by hand (the Settings dialog writes it) — declaring them
# makes the file a home-manager symlink, and the Settings dialog never edits a
# symlinked config, so user settings then belong in extraConfig and a rebuild.
# A rendered config.yml is a world-readable file in /nix/store, so no secret
# goes in a declared setting: environmentFiles names a file outside the store
# (agenix, sops-nix, or one you place yourself) that the unit reads at start,
# and a key left in extraConfig is named in a warning.

let
  # Point this at your checkout of the repository.
  appDir = "%h/.../webui";
  cfg = config.services.awui;
  settingsFormat = pkgs.formats.yaml { };

  # One mesh.peers entry; the nulls never reach the YAML (pkgs.formats.yaml has
  # no null), so peerYaml keeps only what is set. Kept in step with the NixOS
  # module's peerType — the two files are standalone templates, so the shape is
  # duplicated on purpose rather than imported across contrib/.
  peerType = types.submodule {
    options = {
      name = mkOption { type = types.str; description = "The peer's name as config.yml spells it (letters, digits, '.', '_', '-')."; };
      ssh = mkOption { type = types.nullOr types.str; default = null; description = "[user@]host for an SSH stdio link."; };
      docker = mkOption { type = types.nullOr types.str; default = null; description = "Container name or id for a docker/podman exec link."; };
      tls = mkOption { type = types.nullOr types.str; default = null; description = "\"host:port\" for a direct TLS link (P2); the key is pinned, the certificate is not trusted."; };
      ssh_opts = mkOption { type = types.listOf types.str; default = [ ]; description = "Extra ssh argv words (never a shell string)."; };
      awui_path = mkOption { type = types.nullOr types.str; default = null; description = "The remote awui binary when it is not on the remote PATH."; };
      engine = mkOption { type = types.nullOr (types.enum [ "docker" "podman" ]); default = null; description = "The container runtime (default docker)."; };
      inbound_policy = mkOption { type = types.nullOr types.str; default = null; description = "The policy a caller arriving under this peer's name is held to."; };
    };
  };
  peerYaml = p:
    { name = p.name; }
    // optionalAttrs (p.ssh != null) { inherit (p) ssh; }
    // optionalAttrs (p.docker != null) { inherit (p) docker; }
    // optionalAttrs (p.tls != null) { inherit (p) tls; }
    // optionalAttrs (p.ssh_opts != [ ]) { inherit (p) ssh_opts; }
    // optionalAttrs (p.awui_path != null) { inherit (p) awui_path; }
    // optionalAttrs (p.engine != null) { inherit (p) engine; }
    // optionalAttrs (p.inbound_policy != null) { inherit (p) inbound_policy; };

  meshYaml = optionalAttrs cfg.mesh.enable (
    {
      enabled = true;
    }
    // optionalAttrs (cfg.mesh.name != null) { name = cfg.mesh.name; }
    // optionalAttrs (cfg.mesh.listen.host != null) {
      listen = { inherit (cfg.mesh.listen) host port; };
    }
    // optionalAttrs (cfg.mesh.policies != { }) {
      policies = cfg.mesh.policies;
    }
    // optionalAttrs (cfg.mesh.peers != [ ]) {
      peers = map peerYaml cfg.mesh.peers;
    }
  );
  declaredConfig = {
    mesh = meshYaml;
  } // cfg.extraConfig;

  # A key name that looks like a credential, wherever it nests in extraConfig (attributes and lists).
  # home-manager builds config.yml as a store file, readable by every local user,
  # so each such path is worth a warning instead of a silent leak.
  secretWords = [ "api_key" "token" "secret" "password" ];
  secretKeyPaths = attrs: prefix:
    concatMap
      (name:
        let
          value = attrs.${name};
          path = if prefix == "" then name else "${prefix}.${name}";
        in
        optional (isString value && value != "" && any (word: hasInfix word (toLower name)) secretWords) path
        ++ (
          if isAttrs value then
            secretKeyPaths value path
          else if isList value then
            concatLists (genList
              (i: if isAttrs (elemAt value i) then secretKeyPaths (elemAt value i) "${path}[${toString i}]" else [ ])
              (length value))
          else
            [ ]
        ))
      (attrNames attrs);
  extraConfigSecrets = secretKeyPaths cfg.extraConfig "";
in
{
  options.services.awui = {
    # True by default so an existing import of this file keeps defining the
    # unit it always defined; set false (or drop the import) to remove it.
    enable = mkOption {
      type = types.bool;
      default = true;
      description = "Define the awui user service.";
    };

    mesh = {
      enable = mkEnableOption "the awui mesh (delegated tasks on your own machines; off until this is set)";
      name = mkOption {
        type = types.nullOr types.str;
        default = null;
        description = "This machine's mesh name (default: the hostname, as awui spells it).";
      };
      listen = {
        host = mkOption {
          type = types.nullOr types.str;
          default = null;
          description = "The address the direct-TLS listener binds. With no listen block the mesh stays outbound-only: nothing accepts inbound links.";
        };
        port = mkOption {
          type = types.port;
          default = 4784;
          description = "The direct-TLS listener's port.";
        };
      };
      openFirewall = mkOption {
        type = types.bool;
        default = false;
        description = "home-manager cannot open a port (it belongs to NixOS's networking.firewall); this option exists so the same mesh block evaluates in both modules, and only warns.";
      };
      policies = mkOption {
        type = types.attrsOf settingsFormat.type;
        default = { };
        description = "mesh.policies entries as config.yml spells them; an entry merges over the built-in of the same name (none, worker, peer), and \"none\" can never be overridden.";
        example = literalExpression ''
          {
            worker.roots = [ "~/code" ];
          }
        '';
      };
      peers = mkOption {
        type = types.listOf peerType;
        default = [ ];
        description = "The peers this machine may reach (and, for inbound_policy, what arriving callers are held to).";
      };
    };

    extraConfig = mkOption {
      type = settingsFormat.type;
      default = { };
      description = "config.yml keys merged over the mesh block (recursively; extraConfig wins). Declaring it makes the file a home-manager symlink that the Settings dialog never writes, so user settings belong here. A key or token does not: the rendered file is world-readable in /nix/store, so give it to environmentFiles instead.";
    };

    command = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "awui-serve";
      description = ''
        An executable to start instead of the checkout's Node entry point — the
        Rust server's binary, for instance (`awui-serve`). When set, `appDir`
        is only used for the config it renders.
      '';
    };

    environmentFiles = mkOption {
      type = types.listOf types.str;
      default = [ ];
      example = [ "/run/secrets/awui.env" ];
      description = ''
        Files the systemd user unit reads into its environment when it starts
        (`Service.EnvironmentFile`, one KEY=VALUE line each), read where they live
        at that moment, so a secret stays out of /nix/store: name a runtime path
        such as an agenix secret (`config.age.secrets.awui-env.path`), a sops-nix
        one (`config.sops.secrets.awui-env.path`), or a sops template
        (`config.sops.templates."awui.env".path`). A Nix path (`./secret.env`)
        would be copied into the store and is not a string, so it is refused; a
        file built by Nix is a store path and an assertion refuses it.
        awui reads TYPESAFE_API_KEY and CMD_API_KEY (the tool-card normalizer's
        keys, which win over config.yml) and AUTH_USERNAME with AUTH_PASSWORD (the
        login for other devices) from these files, so the user must be able to
        read them. This module declares a systemd unit only: on darwin nothing
        starts awui, and launchd has no environment file, so add an agent of your
        own whose program exports the variables and then execs node — or run the
        server from a shell.
      '';
    };
  };

  config = mkMerge [
    {
      warnings =
        optional cfg.mesh.openFirewall "services.awui.mesh.openFirewall does nothing under home-manager: open the mesh listener's port in NixOS's networking.firewall.allowedTCPPorts yourself."
        ++ optional (extraConfigSecrets != [ ]) ''
          services.awui.extraConfig sets ${concatStringsSep ", " extraConfigSecrets}: a name that looks like a credential,
          and the config.yml home-manager renders is a world-readable file in /nix/store. Keep the "KEY=VALUE" line in a
          file outside the store and name it here instead: environmentFiles = [ config.age.secrets.awui-env.path ]
          (TYPESAFE_API_KEY and CMD_API_KEY for the tool-card normalizer, AUTH_USERNAME and AUTH_PASSWORD for the login).
        '';

      assertions = [
        {
          assertion = all (file: !(hasPrefix "/nix/store/" file)) cfg.environmentFiles;
          message = "services.awui.environmentFiles names a path under /nix/store, where every local user can read it. Point it at a runtime path instead: an agenix or sops-nix secret's .path, or a file you place yourself.";
        }
      ];
    }

    (mkIf cfg.enable {
      systemd.user.services.awui = {
        Unit = {
          Description = "awui: the web UI for Pi, omp, Hermes, and Claude Code";
          # No build yet (or no checkout on this machine): skip instead of restart-looping.
          ConditionPathExists = "${appDir}/dist/server/server/index.js";
        };
        Service = {
          ExecStart =
            if cfg.command == null
            then "${lib.getExe pkgs.nodejs} ${appDir}/dist/server/server/index.js"
            else cfg.command;
          WorkingDirectory = appDir;
          # Port, host and the login come from ~/.config/awui/config.yml; anything set here
          # would override that file.
          Environment = [
            # The shell's toolset: pi and omp live outside the Nix profile, and the
            # agents' own tools (git, rg, sudo, cargo, ...) need the rest.
            "PATH=%h/.local/bin:%h/.node_modules/bin:%h/.cargo/bin:%h/.bun/bin:/run/wrappers/bin:${config.home.profileDirectory}/bin:/etc/profiles/per-user/${config.home.username}/bin:/run/current-system/sw/bin"
          ];
          # Keys the server reads from its environment come from a file read at
          # start, so no secret is ever rendered into the store.
          EnvironmentFile = cfg.environmentFiles;
          # SIGTERM is a clean exit (0), so "on-failure" would leave it dead after a stray kill.
          Restart = "always";
          RestartSec = 5;
          # 78 = bad settings (e.g. HOST=0.0.0.0 without a login): stop and say why in the journal.
          RestartPreventExitStatus = 78;
        };
        Install.WantedBy = [ "default.target" ];
      };
    })

    (mkIf (cfg.mesh.enable || cfg.extraConfig != { }) {
      # The declared mesh block (and extraConfig) as config.yml. If a hand-written
      # config.yml is already there, home-manager refuses the conflict: move its
      # content into extraConfig (and the mesh options), then rebuild.
      xdg.configFile."awui/config.yml" = {
        source = settingsFormat.generate "awui-config.yml" declaredConfig;
        # The Settings dialog reads it (and, being a symlink, refuses to edit it).
      };
    })
  ];
}
