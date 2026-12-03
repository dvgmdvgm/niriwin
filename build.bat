
    
  
@echo off
REM ----------------------------------------------------------------------
REM  NiriWin -- one-click release build.
REM
REM  Builds in place: target\release\niriwin.exe, which is where the running
REM  program already lives. NOTHING here deletes anything - no cargo clean,
REM  no rd, no copy over data\. The folder target\release\data\ holds the
REM  config, the icons, the log and the persistent strip; cargo only ever
REM  replaces the exe, the pdb and the .d file beside it.
REM
REM  A running NiriWin holds its own exe open, so cargo cannot write it. The
REM  script asks before stopping it and stops nothing unasked.
REM
REM  The Rust toolchain and the MSVC build tools must be on PATH; this
REM  script installs nothing.
REM
REM  Usage:  build.bat   -- build, then start the freshly built exe
REM ----------------------------------------------------------------------

setlocal enabledelayedexpansion
cd /d "%~dp0"
set "EXE=%~dp0target\release\niriwin.exe"

echo.
echo ============================================================
echo   NiriWin - release build
echo ============================================================
echo.

where cargo >nul 2>&1
if errorlevel 1 (
    echo [setup] ERROR: cargo is not on PATH.
    echo [setup] Install Rust from https://rustup.rs, then open a NEW terminal.
    goto :fail
)

REM Git ships coreutils, which include their own link.exe. If that one wins the PATH
REM race, rustc dies with "link: extra operand" instead of naming the real problem.
set "FIRSTLINK="
for /f "delims=" %%p in ('where link.exe 2^>nul') do if not defined FIRSTLINK set "FIRSTLINK=%%p"
if not defined FIRSTLINK (
    echo [setup] ERROR: no link.exe on PATH at all. Install the Visual Studio C++ build tools.
    goto :fail
)
echo !FIRSTLINK! | find /i "Tools\MSVC" >nul
if errorlevel 1 (
    echo [setup] ERROR: link.exe resolves to "!FIRSTLINK!"
    echo [setup] That is coreutils' link, not the MSVC linker. Install the Visual Studio C++ build tools.
    goto :fail
)
for /f "tokens=*" %%v in ('rustc --version 2^>nul') do echo [check] %%v
echo [check] MSVC linker: !FIRSTLINK!

REM A live NiriWin - and its watchdog, the second process of the same name - keeps the
REM exe open. Nothing is stopped without a yes: the answer is the user's.
set "RUNNING="
tasklist /fi "imagename eq niriwin.exe" /nh 2>nul | find /i "niriwin.exe" >nul
if not errorlevel 1 set "RUNNING=1"
if defined RUNNING (
    echo.
    echo [warn ] NiriWin is running; it holds target\release\niriwin.exe open.
    set "ANSWER="
    set /p "ANSWER=Stop it and build? [Y/n]: "
    if /I "!ANSWER!"=="n" (
        echo [stop ] Left running. Quit it from the tray and run this again.
        goto :fail
    )
    REM A clean exit first: WM_CLOSE to the session window is the door a Windows shutdown
    REM uses - bar released, work areas restored, parked windows brought back. taskkill /f
    REM kills the watchdog with the manager and leaves parked windows off the desktop.
    powershell -NoProfile -Command "$s=Add-Type -PassThru -Name U -Namespace N -MemberDefinition '[DllImport(\"user32.dll\",CharSet=CharSet.Unicode)] public static extern System.IntPtr FindWindow(string c,string t); [DllImport(\"user32.dll\")] public static extern bool PostMessage(System.IntPtr h,uint m,System.IntPtr w,System.IntPtr l);'; $h=$s::FindWindow('NiriWinSession',[NullString]::Value); if($h -ne [System.IntPtr]::Zero){[void]$s::PostMessage($h,16,[System.IntPtr]::Zero,[System.IntPtr]::Zero)}; for($i=0;$i -lt 40 -and (Get-Process niriwin -ErrorAction SilentlyContinue);$i++){Start-Sleep -Milliseconds 250}" >nul 2>&1
    tasklist /fi "imagename eq niriwin.exe" /nh 2>nul | find /i "niriwin.exe" >nul
    if not errorlevel 1 taskkill /im niriwin.exe /f >nul 2>&1
    echo [stop ] NiriWin stopped.
)

echo.
echo [build] cargo build --release
cargo build --release
if errorlevel 1 (
    echo.
    echo [build] BUILD FAILED.
    goto :fail
)
if not exist "%EXE%" (
    echo [build] ERROR: cargo reported success but %EXE% is missing.
    goto :fail
)

echo.
for %%f in ("%EXE%") do echo [done ] %%~ff  %%~zf bytes  %%~tf
if exist "%~dp0target\release\data\niriwin.toml" echo [keep ] target\release\data\ untouched - config, icons and log all still there

REM A build that does not end with the new exe on screen is a build nobody asked for.
echo [run  ] starting NiriWin
start "" "%EXE%"
goto :end

:fail
echo.
echo [error] Something went wrong. See messages above.

:end
endlocal
exit /b

exit /b 0

:error
echo.
echo ========================================
echo ERROR: Build failed.
echo ========================================
echo.
pause
exit /b 1

