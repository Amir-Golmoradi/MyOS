-- Preserve command-line Tab as a keystroke and suppress built-in completion.
for _, key in ipairs({ "<C-n>", "<C-p>", "<C-x>" }) do
  vim.keymap.set("i", key, "<Nop>", { desc = "Disable insert completion" })
end
for _, key in ipairs({ "<Tab>", "<S-Tab>", "<C-d>", "<C-a>", "<C-l>", "<C-n>", "<C-p>" }) do
  vim.keymap.set("c", key, "<Nop>", { desc = "Disable command completion" })
end
