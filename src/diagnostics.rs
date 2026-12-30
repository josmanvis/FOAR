//! Structured compiler diagnostics (errors + warnings with codes, spans, and hints).
//! Used by `foar check [--strict]`, `foar lsp`, FSM graph verification, and WCAG static analysis.
use crate::parser::CompileError;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub line: usize,
    pub col: usize,
    pub end_col: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip)]
    pub offset: usize,
    #[serde(skip)]
    pub len: usize,
}

impl Diagnostic {
    pub fn at(
        src: &str,
        offset: usize,
        len: usize,
        severity: Severity,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        let at = offset.min(src.len());
        let line = src[..at].matches('\n').count() + 1;
        let line_start = src[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let col = at - line_start + 1;
        let span_len = len.max(1);
        Self {
            code: code.into(),
            severity,
            message: message.into(),
            hint: None,
            line,
            col,
            end_col: col + span_len,
            file: None,
            offset: at,
            len: span_len,
        }
    }

    pub fn error(src: &str, offset: usize, len: usize, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::at(src, offset, len, Severity::Error, code, message)
    }

    pub fn warning(src: &str, offset: usize, len: usize, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::at(src, offset, len, Severity::Warning, code, message)
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn from_compile_error(e: &CompileError) -> Self {
        Self {
            code: "E000".to_string(),
            severity: Severity::Error,
            message: e.message.clone(),
            hint: None,
            line: e.line,
            col: e.col,
            end_col: e.col + 1,
            file: e.file.clone(),
            offset: e.offset,
            len: 1,
        }
    }

    pub fn to_compile_error(&self) -> CompileError {
        let msg = match &self.hint {
            Some(h) => format!("[{}] {} ({})", self.code, self.message, h),
            None => format!("[{}] {}", self.code, self.message),
        };
        CompileError {
            message: msg,
            line: self.line,
            col: self.col,
            file: self.file.clone(),
            offset: self.offset,
        }
    }

    pub fn remap_file(&mut self, file: &str, file_src: &str, rel_offset: usize) {
        let at = rel_offset.min(file_src.len());
        let line = file_src[..at].matches('\n').count() + 1;
        let line_start = file_src[..at].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let col = at - line_start + 1;
        self.file = Some(file.to_string());
        self.line = line;
        self.col = col;
        self.end_col = col + self.len.max(1);
        self.offset = at;
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        match &self.file {
            Some(file) => write!(f, "{}:{}:{}: {}[{}]: {}", file, self.line, self.col, sev, self.code, self.message)?,
            None => write!(f, "{}:{}: {}[{}]: {}", self.line, self.col, sev, self.code, self.message)?,
        }
        if let Some(h) = &self.hint {
            write!(f, "\n  hint: {}", h)?;
        }
        Ok(())
    }
}
