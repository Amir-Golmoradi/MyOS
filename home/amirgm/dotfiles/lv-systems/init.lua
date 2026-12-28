-- NixOS installs Neovim's bundled parsers under lib/nvim.
local nvim_lib = vim.fs.joinpath(vim.fs.dirname(vim.fs.dirname(vim.v.progpath)), "lib", "nvim")
vim.opt.runtimepath = { vim.env.LV_PROFILE, vim.env.VIMRUNTIME, nvim_lib }
vim.opt.packpath = { vim.env.VIMRUNTIME }
vim.opt.exrc = false
require("config.keymaps")
require("config.lazy")
