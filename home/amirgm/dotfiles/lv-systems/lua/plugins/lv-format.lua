-- No completion or LSP-based formatting: only deterministic external formatters.
return {
  {
    "stevearc/conform.nvim",
    opts = function(_, opts)
      -- LazyVim owns format-on-save. Do not set opts.format_on_save: it
      -- is stripped by LazyVim. vim.g.autoformat enables its native hook.
      opts.format_on_save = nil
      opts.default_format_opts = {
        timeout_ms = 10000,
        async = false,
        quiet = false,
        lsp_format = "never",
      }
      opts.formatters.rustfmt = { options = { default_edition = "2024" } }
      opts.formatters_by_ft = {
        c = { "clang-format" },
        cpp = { "clang-format" },
        rust = { "rustfmt" },
        zig = { "zigfmt" },
      }
    end,
  },
  {
    "folke/which-key.nvim",
    optional = true,
    opts = { spec = { { "<leader>l", group = "LV Systems" } } },
  },
  {
    "LazyVim/LazyVim",
    init = function()
      vim.api.nvim_create_user_command("LVFormat", function()
        require("conform").format({ async = false, timeout_ms = 10000, lsp_format = "never" })
      end, { desc = "Format current file using the native formatter" })
      vim.api.nvim_create_user_command("LVFormatToggle", function()
        LazyVim.format.toggle()
      end, { desc = "Toggle format-on-save" })
      vim.keymap.set("n", "<leader>lf", "<cmd>LVFormat<cr>", { desc = "Format file" })
      vim.keymap.set("n", "<leader>lt", "<cmd>LVFormatToggle<cr>", { desc = "Toggle format on save" })
    end,
  },
}
