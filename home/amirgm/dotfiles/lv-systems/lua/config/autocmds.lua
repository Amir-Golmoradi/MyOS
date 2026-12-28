local group = vim.api.nvim_create_augroup("LVSystems", { clear = true })

vim.api.nvim_create_autocmd({ "FileType", "LspAttach", "BufWinEnter" }, {
  group = group,
  callback = function(event)
    local opts = vim.bo[event.buf]
    opts.complete = ""
    opts.completefunc = ""
    opts.omnifunc = ""
    opts.autocomplete = false
  end,
})

vim.api.nvim_create_autocmd("User", {
  group = group,
  pattern = "VeryLazy",
  callback = function()
    vim.schedule(function()
      pcall(vim.api.nvim_del_user_command, "LazyExtras")
    end)
  end,
})
