local markers = { "Cargo.toml", "build.zig", "CMakeLists.txt", "meson.build", "GNUmakefile", "Makefile", "makefile" }

local function choose_task(root, test)
  local function exists(name)
    return vim.uv.fs_stat(root .. "/" .. name) ~= nil
  end

  if exists("Cargo.toml") then
    return { "cargo", test and "test" or "build" }
  end
  if exists("build.zig") then
    return test and { "zig", "build", "test" } or { "zig", "build" }
  end
  if exists("CMakeLists.txt") then
    if test then
      return { "ctest", "--test-dir", "build", "--output-on-failure" }
    end
    return {
      "sh", "-c",
      "cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Debug -DCMAKE_EXPORT_COMPILE_COMMANDS=ON && cmake --build build",
    }
  end
  if exists("meson.build") then
    if test then
      return { "meson", "test", "-C", "build", "--print-errorlogs" }
    end
    return {
      "sh", "-c",
      "if test -f build/build.ninja; then meson compile -C build; else meson setup build --buildtype=debug && meson compile -C build; fi",
    }
  end
  if exists("GNUmakefile") or exists("Makefile") or exists("makefile") then
    return test and { "make", "test" } or { "make" }
  end
end

local function standalone(file, filetype, test)
  if vim.fn.filereadable(file) ~= 1 then
    return
  end
  local dir = vim.fs.dirname(file) .. "/.lv-build"
  local target = dir .. "/" .. vim.fn.fnamemodify(file, ":t:r")
  if filetype == "zig" and test then
    return { "zig", "test", file }
  end
  if filetype == "rust" then
    vim.fn.mkdir(dir, "p")
    if test then
      return { "sh", "-c", 'rustc --edition=2024 --test -g "$1" -o "$2" && "$2"', "lv-test", file, target }
    end
    return { "rustc", "--edition=2024", "-g", file, "-o", target }
  end
  if test then
    return
  end
  if filetype == "zig" then
    vim.fn.mkdir(dir, "p")
    return { "zig", "build-exe", file, "-femit-bin=" .. target }
  end
  if filetype == "c" or filetype == "cpp" then
    local ext = vim.fn.fnamemodify(file, ":e")
    if vim.tbl_contains({ "c", "cc", "cpp", "cxx", "c++", "C" }, ext) then
      local compiler = filetype == "c" and "gcc" or "g++"
      local standard = filetype == "c" and "-std=c17" or "-std=c++23"
      vim.fn.mkdir(dir, "p")
      return { compiler, standard, "-Wall", "-Wextra", "-Wpedantic", "-g", "-O0", file, "-o", target }
    end
  end
end

local function run(test)
  local file = vim.api.nvim_buf_get_name(0)
  local cwd = vim.fn.getcwd()
  local root = (file ~= "" and vim.fs.root(file, markers)) or vim.fs.root(cwd, markers)
  local cmd
  if root then
    cmd = choose_task(root, test)
  else
    cmd = standalone(file, vim.bo.filetype, test)
  end
  if not cmd then
    vim.notify("No supported project or source target found", vim.log.levels.WARN)
    return
  end
  Snacks.terminal.open(cmd, {
    cwd = root or vim.fs.dirname(file),
    win = { position = "bottom", height = 0.35 },
    auto_close = false,
  })
end

return {
  {
    "folke/which-key.nvim",
    opts = { spec = { { "<leader>l", group = "LV Systems" } } },
  },
  {
    "LazyVim/LazyVim",
    init = function()
      vim.api.nvim_create_user_command("LVBuild", function() run(false) end, { desc = "Build native project" })
      vim.api.nvim_create_user_command("LVTest", function() run(true) end, { desc = "Test native project" })
      vim.api.nvim_create_user_command("LVToolcheck", function()
        local tools = {
          "gcc", "g++", "clang", "clang++", "clangd", "clang-format", "cmake", "make", "ninja", "meson",
          "gdb", "lldb", "lldb-dap", "rustc", "cargo", "rustfmt", "rust-analyzer", "zig", "zls",
          "valgrind", "strace", "ltrace", "perf", "trace-cmd", "bpftrace", "heaptrack",
        }
        local missing = vim.tbl_filter(function(tool) return vim.fn.executable(tool) == 0 end, tools)
        if #missing > 0 then
          vim.notify("Missing tools: " .. table.concat(missing, ", "), vim.log.levels.ERROR)
        else
          vim.notify("C, C++, Rust and Zig toolchains are available", vim.log.levels.INFO)
        end
      end, { desc = "Check native toolchains on PATH" })
      vim.keymap.set("n", "<leader>lb", "<cmd>LVBuild<cr>", { desc = "Build project" })
      vim.keymap.set("n", "<leader>lT", "<cmd>LVTest<cr>", { desc = "Test project" })
    end,
  },
}
