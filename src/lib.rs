use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree};

struct ElkExtension {
    cached_binary_path: Option<String>,
}

impl ElkExtension {
    /// Finds the `elk-ls` binary. During development this expects it on
    /// PATH (`cargo install --path elk-ls` or a symlink into your shell's
    /// bin dir). For distribution, swap this out for a GitHub-release
    /// download using `zed::latest_github_release` + `zed::download_file`,
    /// the same way most third-party Zed LSP extensions do.
    fn language_server_binary_path(
        &mut self,
        _language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<String> {
        if let Some(path) = &self.cached_binary_path {
            if std::path::Path::new(path).exists() {
                return Ok(path.clone());
            }
        }

        if let Some(path) = worktree.which("elk-ls") {
            self.cached_binary_path = Some(path.clone());
            return Ok(path);
        }

        Err(
            "elk-ls not found on PATH. Build it with `cargo build --release -p elk-ls` \
             and add the resulting binary to your PATH."
                .to_string(),
        )
    }
}

impl zed::Extension for ElkExtension {
    fn new() -> Self {
        Self {
            cached_binary_path: None,
        }
    }

    fn language_server_command(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        let path = self.language_server_binary_path(language_server_id, worktree)?;
        Ok(zed::Command {
            command: path,
            args: vec![],
            env: worktree.shell_env(),
        })
    }

    /// Forwards connection settings (cluster URL, auth) from the user's
    /// Zed settings.json into the language server as LSP initializationOptions.
    ///
    /// Example settings.json:
    /// {
    ///   "lsp": {
    ///     "elk-ls": {
    ///       "initialization_options": {
    ///         "url": "https://localhost:9200",
    ///         "auth": { "type": "api_key", "value": "..." }
    ///       }
    ///     }
    ///   }
    /// }
    fn language_server_initialization_options(
        &mut self,
        language_server_id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<zed::serde_json::Value>> {
        let settings = zed::settings::LspSettings::for_worktree(language_server_id.as_ref(), worktree)
            .ok()
            .and_then(|s| s.initialization_options)
            .unwrap_or_default();
        Ok(Some(settings))
    }
}

zed::register_extension!(ElkExtension);
