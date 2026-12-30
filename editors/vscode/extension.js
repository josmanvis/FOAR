// Minimal zero-dependency VS Code client for `foar lsp`.
// Bridges VS Code diagnostics, completions, hover, and go-to-definition directly
// to the native Rust `foar lsp` JSON-RPC 2.0 server over stdio.
const cp = require('node:child_process');
const vscode = require('vscode');

let proc = null;
let nextId = 1;
const pending = new Map();
let buf = Buffer.alloc(0);
let diagCollection = null;

function send(msg) {
  if (!proc || !proc.stdin.writable) return;
  const body = Buffer.from(JSON.stringify(msg), 'utf8');
  proc.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
  proc.stdin.write(body);
}

function request(method, params) {
  return new Promise((resolve) => {
    const id = nextId++;
    pending.set(id, resolve);
    send({ jsonrpc: '2.0', id, method, params });
  });
}

function handleMessage(msg) {
  if (msg.id !== undefined && pending.has(msg.id)) {
    const resolve = pending.get(msg.id);
    pending.delete(msg.id);
    resolve(msg.result);
    return;
  }
  if (msg.method === 'textDocument/publishDiagnostics' && diagCollection) {
    const uri = vscode.Uri.parse(msg.params.uri);
    const diags = (msg.params.diagnostics || []).map((d) => {
      const range = new vscode.Range(
        d.range.start.line,
        d.range.start.character,
        d.range.end.line,
        d.range.end.character,
      );
      const sev = d.severity === 2 ? vscode.DiagnosticSeverity.Warning : vscode.DiagnosticSeverity.Error;
      const diag = new vscode.Diagnostic(range, d.message, sev);
      if (d.code) diag.code = d.code;
      return diag;
    });
    diagCollection.set(uri, diags);
  }
}

function onData(chunk) {
  buf = Buffer.concat([buf, chunk]);
  while (true) {
    const sep = buf.indexOf('\r\n\r\n');
    if (sep < 0) return;
    const header = buf.slice(0, sep).toString('utf8');
    const m = /Content-Length:\s*(\d+)/i.exec(header);
    if (!m) {
      buf = buf.slice(sep + 4);
      continue;
    }
    const len = Number(m[1]);
    if (buf.length < sep + 4 + len) return;
    const body = buf.slice(sep + 4, sep + 4 + len).toString('utf8');
    buf = buf.slice(sep + 4 + len);
    try {
      handleMessage(JSON.parse(body));
    } catch {}
  }
}

async function activate(context) {
  const cfg = vscode.workspace.getConfiguration('foar');
  const bin = cfg.get('serverPath', 'foar');
  diagCollection = vscode.languages.createDiagnosticCollection('foar');
  context.subscriptions.push(diagCollection);

  proc = cp.spawn(bin, ['lsp'], { stdio: ['pipe', 'pipe', 'pipe'] });
  proc.stdout.on('data', onData);

  await request('initialize', { processId: process.pid, rootUri: null, capabilities: {} });
  send({ jsonrpc: '2.0', method: 'initialized', params: {} });

  const openDoc = (doc) => {
    if (doc.languageId !== 'foar') return;
    send({
      jsonrpc: '2.0',
      method: 'textDocument/didOpen',
      params: { textDocument: { uri: doc.uri.toString(), languageId: 'foar', version: doc.version, text: doc.getText() } },
    });
  };
  vscode.workspace.textDocuments.forEach(openDoc);
  context.subscriptions.push(
    vscode.workspace.onDidOpenTextDocument(openDoc),
    vscode.workspace.onDidChangeTextDocument((e) => {
      if (e.document.languageId !== 'foar') return;
      send({
        jsonrpc: '2.0',
        method: 'textDocument/didChange',
        params: {
          textDocument: { uri: e.document.uri.toString(), version: e.document.version },
          contentChanges: [{ text: e.document.getText() }],
        },
      });
    }),
    vscode.languages.registerCompletionItemProvider(
      'foar',
      {
        async provideCompletionItems(doc, pos) {
          const res = await request('textDocument/completion', {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          });
          return (res || []).map((item) => {
            const ci = new vscode.CompletionItem(item.label);
            ci.detail = item.detail;
            ci.documentation = item.documentation;
            return ci;
          });
        },
      },
      '.', '@', ':',
    ),
    vscode.languages.registerHoverProvider('foar', {
      async provideHover(doc, pos) {
        const res = await request('textDocument/hover', {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.contents) return null;
        return new vscode.Hover(new vscode.MarkdownString(res.contents.value));
      },
    }),
    vscode.languages.registerDefinitionProvider('foar', {
      async provideDefinition(doc, pos) {
        const res = await request('textDocument/definition', {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        if (!res || !res.uri) return null;
        const r = res.range;
        return new vscode.Location(
          vscode.Uri.parse(res.uri),
          new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character),
        );
      },
    }),
    vscode.languages.registerDocumentSymbolProvider('foar', {
      async provideDocumentSymbols(doc) {
        const res = await request('textDocument/documentSymbol', { textDocument: { uri: doc.uri.toString() } });
        return (res || []).map((s) => {
          const r = s.location.range;
          return new vscode.SymbolInformation(
            s.name,
            s.kind,
            '',
            new vscode.Location(doc.uri, new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character)),
          );
        });
      },
    }),
    vscode.languages.registerReferenceProvider('foar', {
      async provideReferences(doc, pos) {
        const res = await request('textDocument/references', {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
        });
        return (res || []).map((loc) => new vscode.Location(
          vscode.Uri.parse(loc.uri),
          new vscode.Range(loc.range.start.line, loc.range.start.character, loc.range.end.line, loc.range.end.character),
        ));
      },
    }),
    vscode.languages.registerRenameProvider('foar', {
      async provideRenameEdits(doc, pos, newName) {
        const res = await request('textDocument/rename', {
          textDocument: { uri: doc.uri.toString() },
          position: { line: pos.line, character: pos.character },
          newName,
        });
        if (!res || !res.changes) return null;
        const ws = new vscode.WorkspaceEdit();
        for (const [u, edits] of Object.entries(res.changes)) {
          const targetUri = vscode.Uri.parse(u);
          for (const e of edits) {
            ws.replace(targetUri, new vscode.Range(e.range.start.line, e.range.start.character, e.range.end.line, e.range.end.character), e.newText);
          }
        }
        return ws;
      },
    }),
    vscode.languages.registerDocumentFormattingEditProvider('foar', {
      async provideDocumentFormattingEdits(doc) {
        const res = await request('textDocument/formatting', { textDocument: { uri: doc.uri.toString() } });
        return (res || []).map((e) => vscode.TextEdit.replace(
          new vscode.Range(e.range.start.line, e.range.start.character, e.range.end.line, e.range.end.character),
          e.newText,
        ));
      },
    }),
    vscode.languages.registerCodeActionsProvider('foar', {
      async provideCodeActions(doc, _range, ctx) {
        const diags = (ctx.diagnostics || []).map((d) => ({
          message: d.message,
          range: { start: { line: d.range.start.line, character: d.range.start.character }, end: { line: d.range.end.line, character: d.range.end.character } },
        }));
        const res = await request('textDocument/codeAction', {
          textDocument: { uri: doc.uri.toString() },
          context: { diagnostics: diags },
        });
        return (res || []).map((a) => {
          const ca = new vscode.CodeAction(a.title, vscode.CodeActionKind.QuickFix);
          if (a.edit?.changes) {
            const ws = new vscode.WorkspaceEdit();
            for (const [u, edits] of Object.entries(a.edit.changes)) {
              const targetUri = vscode.Uri.parse(u);
              for (const e of edits) {
                ws.replace(targetUri, new vscode.Range(e.range.start.line, e.range.start.character, e.range.end.line, e.range.end.character), e.newText);
              }
            }
            ca.edit = ws;
          }
          return ca;
        });
      },
    }),
    vscode.languages.registerSignatureHelpProvider(
      'foar',
      {
        async provideSignatureHelp(doc, pos) {
          const res = await request('textDocument/signatureHelp', {
            textDocument: { uri: doc.uri.toString() },
            position: { line: pos.line, character: pos.character },
          });
          if (!res || !res.signatures || !res.signatures.length) return null;
          const help = new vscode.SignatureHelp();
          help.signatures = res.signatures.map((s) => {
            const si = new vscode.SignatureInformation(s.label);
            si.parameters = (s.parameters || []).map((p) => new vscode.ParameterInformation(p.label));
            return si;
          });
          help.activeSignature = res.activeSignature || 0;
          help.activeParameter = res.activeParameter || 0;
          return help;
        },
      },
      '(', ',',
    ),
  );
}

async function deactivate() {
  if (proc) {
    await request('shutdown', null).catch(() => {});
    send({ jsonrpc: '2.0', method: 'exit', params: null });
    proc.kill();
    proc = null;
  }
}

module.exports = { activate, deactivate };
