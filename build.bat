@echo off
setlocal EnableExtensions EnableDelayedExpansion
cd /d "%~dp0"
if not defined CARGO_HOME set "CARGO_HOME=%CD%\.cargo-home"

rem Internal worker mode is entered only after the environment is initialized.
if /i "%~1"=="--build" goto build

if not exist "dist" mkdir "dist"
set "BUILD_LOG=%CD%\dist\build-log.txt"

echo [PRECHECK] Auditing build scripts and testing live log capture...
powershell -NoProfile -ExecutionPolicy Bypass -File "scripts\verify-build.ps1" -Root "%CD%"
if errorlevel 1 (
  echo BUILD SCRIPT AUDIT FAILED. No compilation was started.
  pause
  exit /b 1
)

if exist "dist\snapshot.exe" del /q "dist\snapshot.exe"
if exist "dist\snapshot-portable.zip" del /q "dist\snapshot-portable.zip"
if exist "dist\snapshot-source.zip" del /q "dist\snapshot-source.zip"
if exist "dist\snapshot-offline-dependencies.zip" del /q "dist\snapshot-offline-dependencies.zip"
if exist "dist\TEST_REPORT.txt" del /q "dist\TEST_REPORT.txt"
if exist "dist\SHA256SUMS.txt" del /q "dist\SHA256SUMS.txt"

echo [BUILD] Live output is displayed below and saved to dist\build-log.txt
powershell -NoProfile -ExecutionPolicy Bypass -File "scripts\build-live.ps1" -BatchPath "%~f0" -LogPath "%BUILD_LOG%"
set "BUILD_EXIT=%ERRORLEVEL%"

echo.
if "%BUILD_EXIT%"=="0" (
  echo BUILD COMPLETE
  echo EXE: %CD%\dist\snapshot.exe
  echo Portable ZIP: %CD%\dist\snapshot-portable.zip
  echo Source ZIP: %CD%\dist\snapshot-source.zip
  echo Test report: %CD%\dist\TEST_REPORT.txt
  echo SHA256: %CD%\dist\SHA256SUMS.txt
) else (
  echo BUILD FAILED with exit code %BUILD_EXIT%
  echo See full log: %BUILD_LOG%
)
echo.
pause
exit /b %BUILD_EXIT%

:build
echo ==========================================
echo Snapshot 2.0 - Windows x64 release build
echo ==========================================
echo [ENV] CARGO_HOME=%CARGO_HOME%

where cargo >nul 2>nul
if errorlevel 1 (echo ERROR: Install Rust stable MSVC toolchain first.& exit /b 1)
where rustc >nul 2>nul
if errorlevel 1 (echo ERROR: rustc is missing from PATH.& exit /b 1)

rustc --version
cargo --version
rustc -vV | findstr /C:"host: x86_64-pc-windows-msvc" >nul
if errorlevel 1 (
  echo ERROR: This build script requires the x86_64-pc-windows-msvc Rust toolchain.
  rustc -vV
  exit /b 1
)

if not defined VSCMD_VER (
  set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
  if exist "!VSWHERE!" (
    for /f "usebackq tokens=*" %%i in (`"!VSWHERE!" -latest -prerelease -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSINSTALL=%%i"
    if defined VSINSTALL if exist "!VSINSTALL!\Common7\Tools\VsDevCmd.bat" (
      echo Initializing MSVC environment from: !VSINSTALL!
      call "!VSINSTALL!\Common7\Tools\VsDevCmd.bat" -arch=x64 -host_arch=x64
      if errorlevel 1 (echo ERROR: VsDevCmd initialization failed.& exit /b 1)
    )
  )
)
where link.exe >nul 2>nul
if errorlevel 1 (
  echo ERROR: MSVC linker not found in PATH after Visual Studio environment setup.
  echo Detected Visual Studio path: !VSINSTALL!
  echo Check that the x64/x86 MSVC build tools and Windows SDK are installed.
  exit /b 1
)

set "CARGO_MODE="
if exist "vendor\." if exist ".cargo\config.toml" set "CARGO_MODE=--offline"

rem Probe the manifest/lockfile pair without allowing Cargo to mutate the lock.
rem Regenerate only when the lock is missing or stale, then enforce --locked.
echo [LOCK] Validate Cargo.lock against Cargo.toml...
cargo metadata --locked --format-version 1 %CARGO_MODE% >nul 2>nul
if errorlevel 1 (
  echo [LOCK] Cargo.lock is missing or stale; resolving a fresh lockfile...
  if /i "%CARGO_MODE%"=="--offline" (
    cargo generate-lockfile --offline
  ) else (
    cargo generate-lockfile
  )
  if errorlevel 1 (
    echo ERROR: Could not generate a Cargo.lock matching Cargo.toml.
    exit /b 1
  )
)
cargo metadata --locked --format-version 1 %CARGO_MODE% >nul
if errorlevel 1 (
  echo ERROR: Cargo.lock still does not match the manifest or dependencies.
  exit /b 1
)

echo [1/4] Apply canonical Rust formatting...
cargo fmt --all
if errorlevel 1 exit /b 1
echo [1/4] Verify Rust formatting...
cargo fmt --all -- --check
if errorlevel 1 exit /b 1

echo [2/4] Release tests...
cargo test --release --locked %CARGO_MODE%
if errorlevel 1 exit /b 1

(
  echo Snapshot 2.0 - Test Report
  echo Date: %DATE% %TIME%
  echo Command: cargo test --release --locked %CARGO_MODE%
  echo Result: PASS - build script continued only after a zero exit code.
) > "dist\TEST_REPORT.txt"

echo [3/4] Release build...
cargo build --release --locked %CARGO_MODE%
if errorlevel 1 exit /b 1

if not exist "target\release\snapshot.exe" (
  echo ERROR: snapshot.exe not found.
  exit /b 1
)
copy /Y "target\release\snapshot.exe" "dist\snapshot.exe" >nul
if errorlevel 1 exit /b 1
copy /Y "PORTABLE_README.md" "dist\PORTABLE_README.md" >nul
if errorlevel 1 exit /b 1

echo [4/4] Create release archives...
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $items=@('.gitignore','.gitattributes','Cargo.toml','Cargo.lock','rust-toolchain.toml','src','tests','scripts','README.md','CHANGELOG.md','LICENSE','SNAPSHOT_2.0_SPEC.md','AUDIT_STATUS.md','build.bat','prepare_offline.bat','PORTABLE_README.md'); Compress-Archive -Path $items -DestinationPath 'dist\snapshot-source.zip' -Force"
if errorlevel 1 exit /b 1
if not exist "dist\snapshot-source.zip" (echo ERROR: Source archive was not created.& exit /b 1)
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $stage='dist\portable-staging'; if(Test-Path $stage){Remove-Item $stage -Recurse -Force}; New-Item -ItemType Directory -Path $stage | Out-Null; Copy-Item 'dist\snapshot.exe','dist\PORTABLE_README.md' -Destination $stage -Force; Compress-Archive -Path 'dist\portable-staging\*' -DestinationPath 'dist\snapshot-portable.zip' -Force; Remove-Item $stage -Recurse -Force"
if errorlevel 1 exit /b 1
if not exist "dist\snapshot-portable.zip" (echo ERROR: Portable archive was not created.& exit /b 1)
if exist "vendor\." if exist ".cargo\config.toml" (
  powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; Compress-Archive -Path 'Cargo.lock','vendor','.cargo' -DestinationPath 'dist\snapshot-offline-dependencies.zip' -Force"
  if errorlevel 1 exit /b 1
  if not exist "dist\snapshot-offline-dependencies.zip" (echo ERROR: Offline dependency archive was not created.& exit /b 1)
)
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ErrorActionPreference='Stop'; $names=@('snapshot.exe','PORTABLE_README.md','snapshot-portable.zip','snapshot-source.zip','TEST_REPORT.txt'); if(Test-Path 'dist\snapshot-offline-dependencies.zip'){$names+= 'snapshot-offline-dependencies.zip'}; $lines=@(); foreach($name in $names){$file=Join-Path 'dist' $name; if(!(Test-Path -LiteralPath $file -PathType Leaf)){throw ('Missing release artifact: '+$name)}; $hash=Get-FileHash -LiteralPath $file -Algorithm SHA256; $lines+=('{0}  {1}' -f $hash.Hash.ToLowerInvariant(),$name)}; [IO.File]::WriteAllLines('dist\SHA256SUMS.txt',[string[]]$lines,[Text.Encoding]::ASCII)"
if errorlevel 1 exit /b 1

echo Build, tests, packaging and SHA256 generation completed.
exit /b 0
