@echo off
setlocal EnableExtensions
cd /d "%~dp0"
if not defined CARGO_HOME set "CARGO_HOME=%CD%\.cargo-home"
set "OFFLINE_LOG=%CD%\prepare-offline-log.txt"

where cargo >nul 2>nul
if errorlevel 1 (
  echo ERROR: Cargo is required. Install Rust stable MSVC first.
  exit /b 1
)
where rustc >nul 2>nul
if errorlevel 1 (
  echo ERROR: rustc is required.
  exit /b 1
)

echo ==========================================
echo Snapshot 2.0 - OFFLINE DEPENDENCY PREPARE
echo ==========================================
echo CARGO_HOME=%CARGO_HOME%
rustc --version
cargo --version

if not exist ".cargo" mkdir ".cargo"
if exist "vendor" rmdir /s /q "vendor"
if exist ".cargo\config.toml" del /q ".cargo\config.toml"

echo [1/3] Resolve and lock dependencies...
cargo generate-lockfile
if errorlevel 1 goto failed
if not exist "Cargo.lock" (
  echo ERROR: Cargo.lock was not created.
  goto failed
)

echo [2/3] Vendor all target dependencies...
cargo vendor vendor > ".cargo\config.toml"
if errorlevel 1 goto failed
if not exist ".cargo\config.toml" (
  echo ERROR: Cargo vendor configuration was not created.
  goto failed
)
for %%F in (".cargo\config.toml") do if %%~zF LEQ 0 (
  echo ERROR: Cargo vendor configuration is empty.
  goto failed
)
if not exist "vendor\." (
  echo ERROR: Vendor directory was not created.
  goto failed
)

echo [3/3] Verify fully offline dependency resolution...
cargo metadata --locked --offline --format-version 1 >nul
if errorlevel 1 (
  echo ERROR: Offline metadata validation failed.
  goto failed
)

echo.
echo OFFLINE BUNDLE PREPARED AND VERIFIED.
echo Keep Cargo.lock, vendor\ and .cargo\config.toml together.
echo Copy the full project folder to the target Windows PC and run BUILD.bat.
echo Log: %OFFLINE_LOG%
> "%OFFLINE_LOG%" echo Offline preparation completed: %DATE% %TIME%
exit /b 0

:failed
set "FAIL_CODE=%ERRORLEVEL%"
if "%FAIL_CODE%"=="0" set "FAIL_CODE=1"
echo.
echo OFFLINE PREPARATION FAILED. Exit code: %FAIL_CODE%
echo Check the command output above.
>> "%OFFLINE_LOG%" echo Offline preparation failed: %DATE% %TIME% - exit %FAIL_CODE%
exit /b %FAIL_CODE%
