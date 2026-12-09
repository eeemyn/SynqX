@echo off
REM Baut und startet iPhoneSpiegel (Entwicklerversion) (Release = fluessig und sparsam)
cd /d "%~dp0"
cargo run --release
if errorlevel 1 pause
