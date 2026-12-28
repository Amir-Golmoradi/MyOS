local function configure_server(name, opts)
  local defaults = vim.lsp.config[name]
  local before_init = opts.before_init or defaults.before_init
  local on_init = opts.on_init or defaults.on_init
  opts.before_init = function(params, config)
    if before_init then
      before_init(params, config)
    end
    if params.capabilities.textDocument then
      params.capabilities.textDocument.completion = nil
    end
  end
  opts.on_init = function(client, result)
    if on_init then
      on_init(client, result)
    end
    client.server_capabilities.completionProvider = nil
    client.server_capabilities.inlineCompletionProvider = nil
    client.server_capabilities.documentFormattingProvider = false
    client.server_capabilities.documentRangeFormattingProvider = false
  end
end

return {
  { "saghen/blink.cmp", enabled = false },
  { "saghen/blink.compat", enabled = false },
  { "rafamadriz/friendly-snippets", enabled = false },
  { "hrsh7th/nvim-cmp", enabled = false },
  { "folke/lazydev.nvim", enabled = false },
  { "nvim-mini/mini.pairs", enabled = false },
  { "windwp/nvim-ts-autotag", enabled = false },
  { "mfussenegger/nvim-lint", enabled = false },
  { "mason-org/mason.nvim", enabled = false },
  { "mason-org/mason-lspconfig.nvim", enabled = false },
  { "jay-babu/mason-nvim-dap.nvim", enabled = false },
  { "folke/noice.nvim", enabled = false },
  { "folke/tokyonight.nvim", enabled = false },
  { "catppuccin/nvim", name = "catppuccin", enabled = false },
  {
    "loctvl842/monokai-pro.nvim",
    opts = {
      filter = "spectrum",
      terminal_colors = true,
      override_palette = function()
        return { dark2 = "#111013", dark1 = "#151418", background = "#19181c" }
      end,
    },
  },
  {
    "LazyVim/LazyVim",
    opts = { colorscheme = "monokai-pro-spectrum" },
  },
  {
    "neovim/nvim-lspconfig",
    opts = function(_, opts)
      opts.inlay_hints.enabled = false
      opts.servers = {
        ["*"] = opts.servers["*"],
        clangd = {
          cmd = { "clangd", "--background-index", "--clang-tidy" },
          filetypes = { "c", "cpp" },
        },
        rust_analyzer = {
          settings = { ["rust-analyzer"] = { check = { command = "clippy" } } },
        },
        zls = {},
      }
      opts.setup["*"] = configure_server
    end,
  },
  {
    "nvim-treesitter/nvim-treesitter",
    build = false,
    opts = function(_, opts)
      opts.ensure_installed = {}
      opts.install_dir = vim.env.LV_PLUGINS .. "/nvim-treesitter"
    end,
  },
  {
    "folke/snacks.nvim",
    opts = {
      terminal = { shell = vim.fn.exepath("fish") },
      dashboard = {
        preset = {
          keys = {
            { icon = " ", key = "f", desc = "Find file", action = ":lua Snacks.dashboard.pick('files')" },
            { icon = " ", key = "g", desc = "Find text", action = ":lua Snacks.dashboard.pick('live_grep')" },
            { icon = " ", key = "r", desc = "Recent files", action = ":lua Snacks.dashboard.pick('oldfiles')" },
            { icon = " ", key = "q", desc = "Quit", action = ":qa" },
          },
        },
      },
    },
  },
}
