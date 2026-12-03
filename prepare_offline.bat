@echo off
setlocal EnableExtensions
cd /d "%~dp0"
if not defined CARGO_HOME set "CARGO_HOME=%CD%\.cargo-home"

rem Internal worker mode is used by the live PowerShell output/log wrapper.
if /i "%~1"=="--prepare" goto prepare

if not exist "dist" mkdir "dist"
set "OFFLINE_LOG=%CD%\dist\prepare-offline-log.txt"
echo [PRECHECK] Starting offline dependency preparation with live console output.
powershell -NoProfile -ExecutionPolicy Bypass -File "scripts\build-live.ps1" -BatchPath "%~f0" -WorkerArgument "--prepare" -LogPath "%OFFLINE_LOG%"
set "OFFLINE_EXIT=%ERRORLEVEL%"
echo.
if "%OFFLINE_EXIT%"=="0" (
  echo OFFLINE DEPENDENCIES PREPARED.
  echo Keep Cargo.lock, vendor\ and .cargo\config.toml together.
) else (
  echo OFFLINE PREPARATION FAILED with exit code %OFFLINE_EXIT%.
)
echo Full log: %OFFLINE_LOG%
echo.
pause
exit /b %OFFLINE_EXIT%

:prepare
set "OFFLINE_LOG=%CD%\dist\prepare-offline-log.txt"
echo ==========================================
echo Snapshot 2.0 - OFFLINE DEPENDENCY PREPARE
echo ==========================================
echo CARGO_HOME=%CARGO_HOME%

where cargo >nul 2>nul
if errorlevel 1 (
  echo ERROR: Cargo is required. Install Rust stable first.
  exit /b 1
)
where rustc >nul 2>nul
if errorlevel 1 (
  echo ERROR: rustc is required.
  exit /b 1
)

rustc --version
cargo --version

if not exist ".cargo" mkdir ".cargo"
if exist "vendor\." (
  rmdir /s /q "vendor"
  if errorlevel 1 (
    echo ERROR: Could not remove the previous vendor directory.
    exit /b 1
  )
)
if exist ".cargo\config.toml" (
  del /q ".cargo\config.toml"
  if errorlevel 1 (
    echo ERROR: Could not remove the previous Cargo vendor configuration.
    exit /b 1
  )
)

echo [1/5] Resolve and lock dependencies...
cargo generate-lockfile
if errorlevel 1 exit /b 1
if not exist "Cargo.lock" (
  echo ERROR: Cargo.lock was not created.
  exit /b 1
)

echo [2/5] Vendor all target dependencies...
cargo vendor --locked vendor > ".cargo\config.toml"
if errorlevel 1 exit /b 1
if not exist ".cargo\config.toml" (
  echo ERROR: Cargo vendor configuration was not created.
  exit /b 1
)
for %%F in (".cargo\config.toml") do if %%~zF LEQ 0 (
  echo ERROR: Cargo vendor configuration is empty.
  exit /b 1
)
if not exist "vendor\." (
  echo ERROR: Vendor directory was not created.
  exit /b 1
)

echo [3/5] Verify fully offline dependency resolution...
cargo metadata --locked --offline --format-version 1 >nul
if errorlevel 1 (
  echo ERROR: Offline metadata validation failed.
  exit /b 1
)

echo [4/5] Run the complete release test suite offline...
cargo fmt --all
if errorlevel 1 exit /b 1
cargo fmt --all -- --check
if errorlevel 1 exit /b 1
cargo test --release --locked --offline
if errorlevel 1 exit /b 1

echo [5/5] Verify the release build offline...
cargo build --release --locked --offline
if errorlevel 1 exit /b 1

echo [6/6] Create portable offline dependency bundle...
if exist "dist\snapshot-offline-deps.zip" del /q "dist\snapshot-offline-deps.zip"
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; Compress-Archive -Path 'Cargo.lock','vendor','.cargo\config.toml' -DestinationPath 'dist\snapshot-offline-deps.zip' -CompressionLevel Optimal"
if errorlevel 1 exit /b 1
if not exist "dist\snapshot-offline-deps.zip" (
  echo ERROR: Offline dependency archive was not created.
  exit /b 1
)
powershell -NoProfile -ExecutionPolicy Bypass -Command "$z=[IO.Compression.ZipFile]::OpenRead('dist\snapshot-offline-deps.zip'); try { $n=$z.Entries.FullName; if (-not ($n -contains 'Cargo.lock') -or -not ($n -contains '.cargo/config.toml') -or -not ($n -match '^vendor/')) { throw 'Offline archive is incomplete' } } finally { $z.Dispose() }"
if errorlevel 1 exit /b 1

echo.
echo OFFLINE BUNDLE PREPARED, TESTED, BUILT AND PACKAGED.
echo Keep Cargo.lock, vendor\ and .cargo\config.toml together.
exit /b 0
