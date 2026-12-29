@echo off
setlocal
cd /d "%~dp0"

echo === DraftShow (Rust / Tauri v2) Windows Builder ===
echo.

where cargo >nul 2>nul
if %errorlevel% neq 0 (
    echo [ERROR] Rust (cargo) not found.
    echo Install it from https://rustup.rs/ and reopen this window.
    pause
    exit /b 1
)

cargo tauri --version >nul 2>nul
if %errorlevel% neq 0 (
    echo Installing Tauri CLI (first time only)...
    cargo install tauri-cli --version "^2" --locked
    if %errorlevel% neq 0 (
        echo [ERROR] Failed to install tauri-cli.
        pause
        exit /b 1
    )
)

echo Building lightweight DraftShow executable + MSI / NSIS installers...
cargo tauri build
if %errorlevel% neq 0 (
    echo [ERROR] Build failed.
    pause
    exit /b 1
)

echo.
echo [DONE] Output files are in:
echo   src-tauri\target\release\draftshow.exe
echo   src-tauri\target\release\bundle\msi\DraftShow_1.0.0_x64_en-US.msi
echo   src-tauri\target\release\bundle\nsis\DraftShow_1.0.0_x64-setup.exe
echo.
pause
