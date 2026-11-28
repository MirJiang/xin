@echo off
rem Dev entry for the standalone MCP server.
rem
rem The agent previously launched the GUI exe with `--mcp`; Windows then locked
rem target\debug\xin.exe and blocked `cargo build` / `pnpm tauri dev`. Now the MCP
rem lives in its own binary, and this wrapper runs a private copy so a rebuild can
rem replace target\debug\xin-mcp.exe while the old session is still alive.
rem
rem Build it first:  cargo build --manifest-path src-tauri\Cargo.toml --bin xin-mcp
rem (or: node scripts\build-sidecar.cjs)
rem
rem stdout is the MCP JSON-RPC channel: nothing from this script may reach it.
setlocal
set "SRC=%~dp0..\src-tauri\target\debug\xin-mcp.exe"
set "RUN=%LOCALAPPDATA%\xin-mcp\run"

if not exist "%SRC%" (
  echo xin-mcp: standalone binary not found: %SRC% 1>&2
  echo xin-mcp: run `cargo build --bin xin-mcp` or `node scripts\build-sidecar.cjs` first 1>&2
  exit /b 1
)
if not exist "%RUN%" mkdir "%RUN%" >nul 2>nul

rem Drop stale dev copies (a running one is locked and refuses deletion).
del /q "%RUN%\dev-*.exe" >nul 2>nul
rem Legacy copy from the old "GUI exe + --mcp" wrapper.
del /q "%RUN%\xin.exe" >nul 2>nul
set "DST=%RUN%\dev-%RANDOM%%RANDOM%.exe"
copy /y "%SRC%" "%DST%" >nul 2>nul
if errorlevel 1 (
  echo xin-mcp: cannot stage binary at %DST% 1>&2
  exit /b 1
)
"%DST%"
exit /b %ERRORLEVEL%
