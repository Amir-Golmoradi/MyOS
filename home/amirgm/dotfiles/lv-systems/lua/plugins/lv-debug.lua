local function configure()
  local dap = require("dap")
  local function program()
    local path = vim.fn.input("Executable path: ", vim.fn.getcwd() .. "/")
    return path == "" and dap.ABORT or vim.fn.fnamemodify(path, ":p")
  end

  dap.adapters.gdb = { type = "executable", command = "gdb", args = { "-nx", "-i", "dap" } }
  dap.adapters["lldb-dap"] = { type = "executable", command = "lldb-dap" }

  local configs = {}
  for _, adapter in ipairs({ { "GDB", "gdb" }, { "LLDB", "lldb-dap" } }) do
    local name, kind = unpack(adapter)
    local launch = {
      name = name .. " launch",
      type = kind,
      request = "launch",
      program = program,
      cwd = "${workspaceFolder}",
    }
    if kind == "lldb-dap" then
      launch.disableASLR = false
    end
    configs[#configs + 1] = launch
    configs[#configs + 1] = {
      name = name .. " attach",
      type = kind,
      request = "attach",
      pid = require("dap.utils").pick_process,
    }
  end
  for _, ft in ipairs({ "c", "cpp", "rust", "zig" }) do
    dap.configurations[ft] = vim.deepcopy(configs)
  end
end

return {
  { "mfussenegger/nvim-dap", opts = configure },
}
