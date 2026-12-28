# LV Systems managed shell and application.
{ pkgs }:

let
  inherit (pkgs) lib;
  tools = with pkgs; [
    git lazygit fish ripgrep fd
    gcc clang clang-tools gnumake cmake ninja meson pkg-config bear ccache
    binutils elfutils file gdb lldb
    rustc cargo rustfmt clippy rust-analyzer
    zig zls
    valgrind strace ltrace perf trace-cmd bpftrace heaptrack
  ];
  inherit (pkgs.vimPlugins) lazy-nvim nvim-treesitter;
  treesitter = nvim-treesitter.withPlugins (p: [ p.c p.cpp p.rust p.zig p.comment ]);
  # The same pinned commit is available from the upstream GitHub mirror.
  dap = pkgs.vimPlugins.nvim-dap.overrideAttrs {
    src = pkgs.fetchzip {
      url = "https://codeload.github.com/mfussenegger/nvim-dap/tar.gz/45a69eba683a2c448dd9ecfc4de89511f0646b5f";
      hash = "sha256-9NF0+QoHOEAg6pd+oRBxr3ExWLqbvRrIMoMSZvNdqX4=";
      extension = "tar.gz";
    };
  };
  plugins = with pkgs.vimPlugins; {
    inherit LazyVim;
    "lazy.nvim" = lazy-nvim;
    "snacks.nvim" = snacks-nvim;
    "bufferline.nvim" = bufferline-nvim;
    "lualine.nvim" = lualine-nvim;
    "mini.icons" = mini-icons;
    "mini.ai" = mini-ai;
    "nui.nvim" = nui-nvim;
    "plenary.nvim" = plenary-nvim;
    "persistence.nvim" = persistence-nvim;
    "grug-far.nvim" = grug-far-nvim;
    "flash.nvim" = flash-nvim;
    "which-key.nvim" = which-key-nvim;
    "gitsigns.nvim" = gitsigns-nvim;
    "trouble.nvim" = trouble-nvim;
    "todo-comments.nvim" = todo-comments-nvim;
    "ts-comments.nvim" = ts-comments-nvim;
    "conform.nvim" = conform-nvim;
    "nvim-lspconfig" = nvim-lspconfig;
    "nvim-treesitter" = pkgs.symlinkJoin {
      name = "lv-treesitter";
      paths = [ treesitter ] ++ lib.closePropagation treesitter.dependencies;
    };
    "nvim-treesitter-textobjects" = nvim-treesitter-textobjects;
    "nvim-dap" = dap;
    "nvim-dap-ui" = nvim-dap-ui.overrideAttrs { dependencies = [ dap nvim-nio ]; };
    "nvim-nio" = nvim-nio;
    "nvim-dap-virtual-text" = nvim-dap-virtual-text.overrideAttrs { dependencies = [ dap ]; };
    "monokai-pro.nvim" = monokai-pro-nvim;
  };
  pluginTree = pkgs.linkFarm "lv-plugins" (lib.mapAttrsToList (name: path: {
    inherit name path;
  }) plugins);
  profile = builtins.path {
    path = ../home/amirgm/dotfiles/lv-systems;
    name = "lv-profile";
  };
  shellEnv = {
    RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
  };
  launcher = pkgs.writeShellApplication {
    name = "lv-systems";
    runtimeInputs = [ pkgs.neovim pkgs.kitty ] ++ tools;
    runtimeEnv = shellEnv;
    text = ''
      if [[ "''${1:-}" == --shell ]]; then
        shift
        exec fish "$@"
      fi

      export NVIM_APPNAME=lv-systems
      export LV_PROFILE="${profile}"
      export LV_PLUGINS="${pluginTree}"
      export LV_LAZYVIM_JSON="${pkgs.writeText "lv-lazyvim.json" (builtins.toJSON {
        version = 8;
        install_version = 8;
        extras = [ ];
      })}"

      if [[ "''${1:-}" == --kitty ]]; then
        shift
        exec kitty -o 'font_family=Hack Nerd Font Mono' \
          nvim -u "$LV_PROFILE/init.lua" "$@"
      fi
      exec nvim -u "$LV_PROFILE/init.lua" "$@"
    '';
  };
in
{
  app = pkgs.runCommand "lv-systems" { meta.mainProgram = "lv"; } ''
    mkdir -p "$out/bin"
    ln -s ${launcher}/bin/lv-systems "$out/bin/lv"
    ln -s ${launcher}/bin/lv-systems "$out/bin/lv-systems"
  '';

  shell = pkgs.mkShell {
    name = "lv-systems";
    packages = tools;
    buildInputs = with pkgs; [ openssl zlib liburing ];
    env = shellEnv;
  };
}
