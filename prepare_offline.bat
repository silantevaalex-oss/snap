@echo off
setlocal EnableExtensions
cd /d "%~dp0"
if not defined CARGO_HOME set "CARGO_HOME=%CD%\.cargo-home"
where cargo >nul 2>nul || (echo ERROR: Cargo is required.& exit /b 1)
echo Generating locked dependency graph...
cargo generate-lockfile
if errorlevel 1 exit /b 1
if not exist ".cargo" mkdir ".cargo"
echo Vendoring all Rust dependencies for offline builds...
cargo vendor vendor > ".cargo\config.toml"
if errorlevel 1 exit /b 1
echo.
echo Offline bundle prepared.
echo Keep Cargo.lock, vendor\ and .cargo\config.toml together with the source.
echo Copy the full project folder to the target Windows PC and run BUILD.bat.
endlocal
