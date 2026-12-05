@echo off
setlocal
set "EXE=%~dp0dist\snapshot.exe"
if not exist "%EXE%" set "EXE=%~dp0target\release\snapshot.exe"
if not exist "%EXE%" (
  echo Snapshot executable not found.
  echo Build the project first with BUILD.bat.
  pause
  exit /b 2
)
echo Running Snapshot matching self-test...
"%EXE%" --test-matching
set "RESULT=%ERRORLEVEL%"
echo.
if "%RESULT%"=="0" (
  echo MATCHING TEST PASSED
) else (
  echo MATCHING TEST FAILED ^(exit code %RESULT%^)
)
pause
exit /b %RESULT%
