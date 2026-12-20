vim.api.nvim_create_autocmd("VimEnter", { once = true, callback = function()
  vim.defer_fn(function()
    local ok, err = xpcall(function()
      -- lazy.lua must keep dependency-only store plugins out of startup.
      local startup = require("lazy.core.config").plugins
      for _, name in ipairs({ "friendly-snippets", "LuaSnip" }) do
        assert(not startup[name]._.loaded, "Dependency loaded during startup: " .. name)
      end
      -- Headless startup never emits UIEnter, which used to leave the entire
      -- VeryLazy UI untested and allowed a broken lualine to pass this check.
      vim.api.nvim_exec_autocmds("UIEnter", { modeline = false })
      assert(vim.wait(2000, function() return vim.g.did_very_lazy end), "VeryLazy did not run")
      assert(vim.deep_equal(vim.g.root_spec, { "cwd" }), "Picker roots must follow the working directory")
      require("lazyvim.config").load("keymaps")
      local cwd = vim.fn.getcwd()
      local file_dir = vim.fn.stdpath("config")
      assert(file_dir ~= cwd, "Grep test needs distinct file and working directories")
      local buffer = vim.api.nvim_create_buf(false, false)
      local original_grep = Snacks.picker.grep
      local grep_options
      Snacks.picker.grep = function(options) grep_options = options end
      local function check_grep(key, expected_dir)
        local mapping = vim.fn.maparg((vim.g.mapleader or "\\") .. key, "n", false, true)
        grep_options = nil
        vim.api.nvim_buf_call(buffer, mapping.callback)
        assert(grep_options and grep_options.cwd == expected_dir, "Expected <leader>" .. key .. " to grep " .. expected_dir)
      end
      check_grep("sG", cwd)
      vim.api.nvim_buf_set_name(buffer, file_dir .. "/grep-test.lua")
      check_grep("sg", cwd)
      check_grep("/", cwd)
      check_grep("sG", file_dir)
      Snacks.picker.grep = original_grep
      vim.api.nvim_buf_delete(buffer, {})
      require("lazy").load({ plugins = { "LuaSnip", "blink.cmp", "nvim-treesitter" } })
      local plugins = require("lazy.core.config").plugins
      assert(plugins["lualine.nvim"]._.loaded, "lualine did not load")
      assert(plugins["trouble.nvim"]._.loaded, "Trouble was required without loading its plugin")
      local symbols = require("trouble").statusline({ mode = "symbols" })
      assert(type(symbols.get) == "function" and type(symbols.has) == "function", "Trouble symbols failed")
      assert(#require("lualine").get_config().sections.lualine_c > 0, "lualine setup failed")
      assert(type(require("luasnip")) == "table")
      assert(require("luasnip.util.jsregexp"), "LuaSnip regex transformations are unavailable")
      assert(type(require("blink.cmp")) == "table")
      local native = assert(package.loadlib(vim.env.NVIM_NIX_PLUGIN_ROOT .. "/blink.cmp/target/release/libblink_cmp_fuzzy.so", "luaopen_blink_cmp_fuzzy"))
      assert(type(native()) == "table")
      assert(vim.wait(2000, function()
        return require("blink.cmp.fuzzy").implementation_type == "rust"
      end), "Blink did not initialize its Rust fuzzy matcher")
      assert(LazyVim.treesitter.have("lua"), "LazyVim did not discover the Nix parsers")
      local specs = vim.json.decode(table.concat(vim.fn.readfile(vim.env.NVIM_MIGRATION_PARSER_MANIFEST), "\n"))
      local languages = vim.tbl_map(function(spec) return spec.name end, specs)
      for _, lang in ipairs(languages) do
        assert(vim.treesitter.language.add(lang), "Missing parser: " .. lang)
        assert(vim.treesitter.query.get(lang, "highlights"), "Missing highlight queries: " .. lang)
        for _, query in ipairs({ "locals", "folds", "indents", "injections" }) do
          vim.treesitter.query.get(lang, query)
        end
      end
      for lang, text in pairs({ lua = "local value = 1", python = "value = 1\n", c = "int main(void) { return 0; }", latex = [[\documentclass{article}\begin{document}Hello\end{document}]], typst = "= Hello\n" }) do
        local parser = vim.treesitter.get_string_parser(text, lang)
        local trees = parser:parse()
        assert(#trees > 0 and not trees[1]:root():has_error(), "Parser rejected sample: " .. lang)
      end
      assert(vim.v.errmsg == "", vim.v.errmsg)
      assert(#_G.migration_errors == 0, table.concat(_G.migration_errors, "\n"))
      io.stdout:write("Migration Neovim smoke passed: UI startup, Trouble/lualine, LuaSnip, completion, " .. #languages .. " parsers and queries, five sample parses\n")
    end, debug.traceback)
    if not ok then
      io.stderr:write(err .. "\n")
      vim.cmd("cquit 1")
    else
      vim.cmd("qa!")
    end
  end, 2000)
end })
