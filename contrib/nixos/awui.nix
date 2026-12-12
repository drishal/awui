{ config, lib, pkgs, ... }:

with lib;

# awui as a NixOS system service, with linked computers (docs/computers.md) as
# a submodule. The link block is rendered into config.yml with
# pkgs.formats.yaml, so the file awui reads stays declarative: a rebuild
# changes reachability, and nothing on the running machine edits it (the
# Settings dialog cannot save here — put user settings in extraConfig and
# rebuild). Links, grants and names are state, not config: they live in the
# state directory's link/ folder and are edited only through Settings →
# Computers or `awui computer`. The rendered file is world-readable in the Nix
# store, so no secret goes in it: environmentFiles names a runtime file the
# unit reads at start (an agenix or sops-nix secret), and a key left in
# extraConfig is named in a warning.
#
#   services.awui = {
#     enable = true;
#     # package = ...;              # a checkout built with `npm ci && npm run build`
#     #                              # (bin/awui on its PATH output), or the compiled binary
#     readWritePaths = [ "/srv/code" ];   # every folder agents work in
#     # environmentFiles = [ config.age.secrets.awui-env.path ];  # keys, read at start
#     link = {
#       enable = true;
#       reachableOn = "network";            # tailscale | network | "host:port"
#       # port = 4784;                      # the link port; 4784 by default
#     };
#   };
#
# Status: systemctl status awui — Logs: journalctl -u awui -n 20
# The link parts are documented in docs/computers.md, including pairing and
# `awui computer` for machines this module does not manage.

let
  cfg = config.services.awui;
  settingsFormat = pkgs.formats.yaml { };

  # The link submodule (docs/computers.md): enable and reachability. Links,
  # grants and names are state, not config; nothing here holds them.
  linkOpts = {
    options = {
      enable = mkEnableOption "linked computers (docs/computers.md; off until this is set)";
      name = mkOption {
        type = types.nullOr types.str;
        default = null;
        description = "This computer's name (default: the hostname, first letter capitalised).";
      };
      reachableOn = mkOption {
        type = types.nullOr types.str;
        default = null;
        description = "This computer's reachability: tailscale, network, or an explicit numeric host:port socket (config.yml's link.reachable_on).";
      };
      port = mkOption {
        type = types.nullOr types.port;
        default = null;
        description = "The link port (default 4784, must match an explicit reachable_on socket's port, and may be 0 only there).";
      };
      openFirewall = mkOption {
        type = types.bool;
        default = false;
        description = "Open the link port in networking.firewall. Off by default: nothing listens until a computer is linked or a pairing window is open, but an open port is still a decision to make on purpose.";
      };
    };
  };

  # config.yml as awui reads it: the service's own settings, the link block when
  # it is on, and extraConfig last (recursiveUpdate, so it wins).
  linkYaml = optionalAttrs cfg.link.enable (
    {
      enabled = true;
    }
    // optionalAttrs (cfg.link.name != null) { name = cfg.link.name; }
    // optionalAttrs (cfg.link.reachableOn != null) { reachable_on = cfg.link.reachableOn; }
    // optionalAttrs (cfg.link.port != null) { port = cfg.link.port; }
  );
  configYaml = settingsFormat.generate "awui-config.yml" (
    {
      port = cfg.port;
      host = cfg.host;
    }
    // optionalAttrs (linkYaml != { }) { link = linkYaml; }
    // cfg.extraConfig
  );

  # A key name that looks like a credential, wherever it nests in extraConfig (attributes and lists).
  # The rendered config.yml sits in the store, readable by every local user, so
  # each such path is worth a warning instead of a silent leak.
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
    enable = mkEnableOption "awui: the web UI for Pi, omp, Hermes, Claude Code, and the other coding agents";

    package = mkPackageOption pkgs "awui" {
      example = "pkgs.awui";
      # A checkout built with `npm ci && npm run build` also works: it must
      # provide bin/awui (meta.mainProgram "awui"), which runs the server.
      # The Rust server is the same program under another name: its package
      # provides bin/awui-serve, so either set `meta.mainProgram = "awui-serve"`
      # in that package or name the executable with `services.awui.command`.
    };

    command = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "awui-serve";
      description = ''
        The executable to start, when it is not the one `getExe` finds in
        `package`. The Rust server's binary is `awui-serve`; a package that
        says `meta.mainProgram = "awui-serve"` needs nothing here.
      '';
    };

    user = mkOption {
      type = types.str;
      default = "awui";
      description = "The service runs as this user; the built-in one is created, a custom one must already exist (and be in the awui group).";
    };

    group = mkOption {
      type = types.str;
      default = "awui";
      description = "The group the config file and the runtime directory are held to; the built-in one is created.";
    };

    stateDir = mkOption {
      type = types.str;
      default = "/var/lib/awui";
      description = "The state folder (identity, pins, audit log, attach socket). Outside /var/lib it is created before the service starts.";
    };

    port = mkOption {
      type = types.port;
      default = 4783;
      description = "The web server's port (127.0.0.1 unless host says otherwise); rendered into config.yml, so the setting and the file agree.";
    };

    host = mkOption {
      type = types.str;
      default = "127.0.0.1";
      description = "The web server's bind address; 0.0.0.0 serves the LAN and needs a login (config.yml or extraConfig's device logins).";
    };

    readWritePaths = mkOption {
      type = types.listOf types.str;
      default = [ ];
      description = "Folders the agents work in. ProtectSystem=strict makes the whole tree read-only, so every project folder must be listed here.";
      example = [ "/srv/code" ];
    };

    environmentFiles = mkOption {
      type = types.listOf types.str;
      default = [ ];
      example = [ "/run/secrets/awui.env" ];
      description = ''
        Files systemd reads into the unit's environment when it starts
        (`EnvironmentFile=`, one KEY=VALUE line each). The file is read where it
        lives at that moment, so a secret stays out of /nix/store: name a runtime
        path such as an agenix secret (`config.age.secrets.awui-env.path`), a
        sops-nix one (`config.sops.secrets.awui-env.path`), or a sops template
        (`config.sops.templates."awui.env".path`). A Nix path (`./secret.env`)
        would be copied into the store and is not a string, so it is refused; a
        file built by Nix is a store path and an assertion refuses it.
        awui reads TYPESAFE_API_KEY and CMD_API_KEY (the tool-card normalizer's
        keys, which win over config.yml) and AUTH_USERNAME with AUTH_PASSWORD (the
        login for other devices) from these files. systemd reads them as root
        before it drops privileges, so they may be root-only. config.yml carries
        the other settings; a key in extraConfig lands in the world-readable
        store instead.
      '';
    };

    extraConfig = mkOption {
      type = settingsFormat.type;
      default = { };
      description = "config.yml keys merged over the ones above (recursively; extraConfig wins). The Settings dialog cannot write a rendered config, so user settings belong here. A key or token does not: it would be world-readable in /nix/store, so give it to environmentFiles instead.";
    };

    link = linkOpts;
  };

  config = mkIf cfg.enable (mkMerge [
    {
      assertions = [
        {
          assertion = cfg.user == "awui" || config.users.users ? ${cfg.user};
          message = "services.awui.user is set to \"${cfg.user}\", which no user block creates; add users.users.\"${cfg.user}\".";
        }
        {
          assertion = (cfg.link.reachableOn != null && !(cfg.link.reachableOn == "tailscale" || cfg.link.reachableOn == "network")) -> (hasInfix "." cfg.link.reachableOn);
          message = "services.awui.link.reachable_on must be tailscale, network, or a numeric host:port socket address.";
        }
        {
          assertion = all (file: !(hasPrefix "/nix/store/" file)) cfg.environmentFiles;
          message = "services.awui.environmentFiles names a path under /nix/store, where every local user can read it and Nix records it before the unit starts. Point it at a runtime path instead: an agenix or sops-nix secret's .path, or a file you place yourself.";
        }
      ];

      warnings = optional (extraConfigSecrets != [ ]) ''
        services.awui.extraConfig sets ${concatStringsSep ", " extraConfigSecrets}: a name that looks like a credential,
        and the config.yml it renders sits in /nix/store, where every local user can read it. Keep the "KEY=VALUE" line
        in a file outside the store and name it here instead: environmentFiles = [ config.age.secrets.awui-env.path ]
        (TYPESAFE_API_KEY and CMD_API_KEY for the tool-card normalizer, AUTH_USERNAME and AUTH_PASSWORD for the login).
      '';

      users.groups = mkIf (cfg.group == "awui") { awui = { }; };
      users.users = mkIf (cfg.user == "awui") {
        awui = {
          isSystemUser = true;
          group = cfg.group;
          description = "awui service user";
          home = cfg.stateDir;
        };
      };

      environment.etc."awui/config.yml" = {
        source = configYaml;
        mode = "0400";
        user = cfg.user;
        group = cfg.group;
      };

      networking.firewall.allowedTCPPorts = mkIf (cfg.link.enable && cfg.link.openFirewall && cfg.link.port != null) [ cfg.link.port ];

      systemd.services.awui = {
        description = "awui: the web UI for Pi, omp, Hermes, and Claude Code";
        wantedBy = [ "multi-user.target" ];
        after = [ "network.target" ];

        serviceConfig = {
          Type = "exec";
          User = cfg.user;
          Group = cfg.group;
          # Port, host, and the link come from the rendered config.yml.
          ExecStart =
            if cfg.command == null
            then "${getExe cfg.package}"
            else "${cfg.package}/bin/${cfg.command}";
          Environment = [
            "AWUI_CONFIG_DIR=/etc/awui"
            "AWUI_STATE_DIR=${cfg.stateDir}"
            "XDG_RUNTIME_DIR=/run/awui"
          ];
          # Keys the server reads from its environment come from a file read at
          # start, so no secret is ever rendered into the store.
          EnvironmentFile = cfg.environmentFiles;
          RuntimeDirectory = "awui";
          RuntimeDirectoryMode = "0700";
          StateDirectory = mkIf (cfg.stateDir == "/var/lib/awui") "awui";
          StateDirectoryMode = "0700";
          ExecStartPre =
            mkIf (cfg.stateDir != "/var/lib/awui")
              "+${pkgs.coreutils}/bin/mkdir -p ${cfg.stateDir}";
          # The hardening the spec asks for: the state folder and the folders
          # agents work in are the only writable places, /tmp is private (the
          # paste store lives there), and the sockets awui needs are the Unix
          # one and IP. ProtectHome is left off on purpose: project folders
          # under /home are writable only when readWritePaths names them.
          NoNewPrivileges = true;
          ProtectSystem = "strict";
          ReadWritePaths = [ cfg.stateDir "/etc/awui" ] ++ cfg.readWritePaths;
          PrivateTmp = true;
          RestrictAddressFamilies = [ "AF_UNIX" "AF_INET" "AF_INET6" ];
          Restart = "on-failure";
          RestartSec = 5;
          # 78 = bad settings (HOST=0.0.0.0 without a login, a broken config.yml):
          # stop and say why in the journal, don't restart into the same refusal.
          RestartPreventExitStatus = 78;
        };
      };
    }
  ]);
}
