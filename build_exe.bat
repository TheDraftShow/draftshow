@echo off
setlocal
cd /d "%~dp0"

echo === DraftShow Windows .exe Builder ===
echo.

if not exist "draftshow_public.html" (
    echo [ERROR] draftshow_public.html not found in this folder.
    pause
    exit /b 1
)
if not exist "draftshow_app.py" (
    echo [ERROR] draftshow_app.py not found in this folder.
    pause
    exit /b 1
)

where python >nul 2>nul
if %errorlevel% equ 0 (
    set "PY=python"
) else (
    where py >nul 2>nul
    if %errorlevel% equ 0 (
        set "PY=py -3"
    ) else (
        echo [ERROR] Python 3 not found. Install Python 3 from python.org or the Microsoft Store.
        pause
        exit /b 1
    )
)

echo Checking for PyInstaller...
%PY% -m PyInstaller --version >nul 2>nul
if %errorlevel% neq 0 (
    echo Installing PyInstaller...
    %PY% -m pip install --upgrade pyinstaller
    if %errorlevel% neq 0 (
        echo [ERROR] Failed to install PyInstaller.
        pause
        exit /b 1
    )
)

echo Checking for pywebview (native desktop window)...
%PY% -c "import webview" >nul 2>nul
if %errorlevel% neq 0 (
    echo Installing pywebview...
    %PY% -m pip install --upgrade pywebview
    if %errorlevel% neq 0 (
        echo [WARN] pywebview install failed - building with browser App Mode fallback instead.
    )
)

set "ICON_ARG="
set "ICON_DATA="
if exist "draftshow.ico" (
    set "ICON_ARG=--icon=draftshow.ico"
    set "ICON_DATA=--add-data draftshow.ico;."
    echo Using custom icon: draftshow.ico
)

echo Building dist\DraftShow.exe ...
%PY% -m PyInstaller --onefile --noconsole --clean --name DraftShow %ICON_ARG% --add-data "draftshow_public.html;." %ICON_DATA% --collect-data webview draftshow_app.py
if %errorlevel% neq 0 (
    echo [ERROR] PyInstaller build failed.
    pause
    exit /b 1
)

echo.
echo [DONE] Built successfully: dist\DraftShow.exe
echo User settings auto-save to: %%APPDATA%%\DraftShow\draftshow_data.json
echo Note: Unsigned .exe files show a Windows SmartScreen prompt until code-signed (click "More info" -^> "Run anyway").
echo.
pause
