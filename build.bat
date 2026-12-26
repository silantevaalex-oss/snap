@echo off
setlocal
cd /d "%~dp0"
cargo test
if errorlevel 1 (
  echo Tests failed.
  pause
  exit /b 1
)
cargo build --release
if errorlevel 1 (
  echo Release build failed.
  pause
  exit /b 1
)
echo.
echo NEXUS 3.0 build successful: target\release\nexus.exe
pause
