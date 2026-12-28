local plugins = assert(vim.env.LV_PLUGINS, "Launch this profile with lv")
vim.opt.runtimepath:prepend(plugins .. "/lazy.nvim")
vim.g.lazyvim_json = vim.env.LV_LAZYVIM_JSON
vim.g.lazyvim_check_order = false
vim.g.lazyvim_news = { lazyvim = false, neovim = false }

require("lazy").setup({
  spec = {
    { "LazyVim/LazyVim", import = "lazyvim.plugins" },
    { import = "lazyvim.plugins.extras.dap.core" },
    { import = "plugins.lv-core" },
    { import = "plugins.lv-debug" },
    { import = "plugins.lv-format" },
    { import = "plugins.lv-tasks" },
  },
  dev = { path = plugins, patterns = { "" }, fallback = false },
  local_spec = false,
  install = { missing = false },
  checker = { enabled = false },
  change_detection = { enabled = false },
  lockfile = vim.fn.stdpath("state") .. "/lazy-lock.json",
  performance = { rtp = { reset = false } },
  rocks = { enabled = false },
})
