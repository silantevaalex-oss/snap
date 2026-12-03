@echo off
setlocal
cargo test
if errorlevel 1 exit /b 1
cargo build --release
if errorlevel 1 exit /b 1
echo.
echo Build complete: target\release\snapshot.exe
