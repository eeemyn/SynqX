@echo off
REM Baut und startet den UI-Prototyp von iPhoneSpiegel (Release = fluessig und sparsam)
cd /d "%~dp0"
cargo run --release
if errorlevel 1 pause
