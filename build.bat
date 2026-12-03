@echo off
setlocal EnableExtensions
cd /d "%~dp0"
if not defined CARGO_HOME set "CARGO_HOME=%CD%\.cargo-home"

echo ==========================================
echo Snapshot 2.0 - Windows x64 release build
echo ==========================================

where cargo >nul 2>nul || (echo ERROR: Install Rust stable MSVC toolchain first.& exit /b 1)
where rustc >nul 2>nul || (echo ERROR: rustc is missing from PATH.& exit /b 1)
if not exist "Cargo.lock" (
  echo Cargo.lock is missing; resolving and locking dependencies...
  cargo generate-lockfile
  if errorlevel 1 exit /b 1
)

rustc --version
cargo --version
if not exist "dist" mkdir "dist"

set CARGO_MODE=
if exist "vendor\." if exist ".cargo\config.toml" set CARGO_MODE=--offline

echo [1/4] Format check...
cargo fmt --all
if errorlevel 1 exit /b 1

echo [2/4] Release tests...
cargo test --release %CARGO_MODE%
if errorlevel 1 exit /b 1

echo [3/4] Release build...
cargo build --release %CARGO_MODE%
if errorlevel 1 exit /b 1

if not exist "target\release\snapshot.exe" (
  echo ERROR: snapshot.exe not found.
  exit /b 1
)
copy /Y "target\release\snapshot.exe" "dist\snapshot.exe" >nul
if errorlevel 1 exit /b 1
copy /Y "PORTABLE_README.md" "dist\PORTABLE_README.md" >nul

echo [4/4] Create release archives...
powershell -NoProfile -ExecutionPolicy Bypass -Command "$items=@('Cargo.toml','Cargo.lock','rust-toolchain.toml','src','tests','README.md','CHANGELOG.md','LICENSE','SNAPSHOT_2.0_SPEC.md','build.bat','prepare_offline.bat','PORTABLE_README.md'); Compress-Archive -Path $items -DestinationPath 'dist\snapshot-source.zip' -Force"
if errorlevel 1 exit /b 1
powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path 'dist\snapshot.exe','dist\PORTABLE_README.md' -DestinationPath 'dist\snapshot-portable.zip' -Force"
if errorlevel 1 exit /b 1
if exist "vendor\." if exist ".cargo\config.toml" powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path 'Cargo.lock','vendor','.cargo' -DestinationPath 'dist\\snapshot-offline-dependencies.zip' -Force"
powershell -NoProfile -ExecutionPolicy Bypass -Command "Get-ChildItem 'dist' -File | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | Get-FileHash -Algorithm SHA256 | ForEach-Object { '{0}  {1}' -f $_.Hash.ToLower(), (Split-Path $_.Path -Leaf) } | Set-Content 'dist\SHA256SUMS.txt'"
if errorlevel 1 exit /b 1

echo.
echo BUILD COMPLETE
echo EXE: %CD%\dist\snapshot.exe
echo Portable ZIP: %CD%\dist\snapshot-portable.zip
echo Source ZIP: %CD%\dist\snapshot-source.zip
echo SHA256: %CD%\dist\SHA256SUMS.txt
endlocal
