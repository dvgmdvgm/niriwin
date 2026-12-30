
    
  
@echo off
REM ----------------------------------------------------------------------
REM  NiriWin -- one-click release build.
REM
REM  cargo builds into target\release\; the exe and its pdb are then copied
REM  to dist\, which is where the program lives and runs. NOTHING here deletes
REM  anything - no cargo clean, no rd, no copy over data\. The folder
REM  dist\data\ holds the config, the icons, the log and the persistent strip.
REM
REM  A running NiriWin holds its own exe open, so it cannot be replaced. The
REM  script asks before stopping it and stops nothing unasked.
REM
REM  The Rust toolchain and the MSVC build tools must be on PATH; this
REM  script installs nothing.
REM
REM  Usage:  build.bat   -- build, then start dist\niriwin.exe
REM ----------------------------------------------------------------------

setlocal enabledelayedexpansion
cd /d "%~dp0"
set "BUILT=%~dp0target\release"
set "DIST=%~dp0dist"
set "EXE=%DIST%\niriwin.exe"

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
    echo [warn ] NiriWin is running; it holds its own exe open.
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
if not exist "%BUILT%\niriwin.exe" (
    echo [build] ERROR: cargo reported success but !BUILT!\niriwin.exe is missing.
    goto :fail
)

if not exist "%DIST%" mkdir "%DIST%"
REM Up to 0.4.1 the program ran from target\release\. Its data\ moves over once.
if not exist "%DIST%\data" if exist "%BUILT%\data" (
    move "%BUILT%\data" "%DIST%\data" >nul
    if errorlevel 1 (
        echo [dist ] ERROR: could not move !BUILT!\data to !DIST!\data.
        goto :fail
    )
    echo [dist ] moved target\release\data\ to dist\data\
)
REM The pdb goes along: with it a backtrace names file and line.
for %%f in (niriwin.exe niriwin.pdb) do (
    copy /y "%BUILT%\%%f" "%DIST%\" >nul
    if errorlevel 1 (
        echo [dist ] ERROR: could not copy %%f to !DIST!.
        goto :fail
    )
)

echo.
for %%f in ("%EXE%") do echo [done ] %%~ff  %%~zf bytes  %%~tf
if exist "%DIST%\data\niriwin.toml" echo [keep ] dist\data\ untouched - config, icons and log all still there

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

