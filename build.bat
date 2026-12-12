@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
title FlagPost - Build

where cargo >nul 2>nul
if errorlevel 1 goto :no_cargo

rem Lokale Pfade (Benutzername, Projektordner) nicht in die exe schreiben.
set "PROJECT_DIR=%CD%"
if not exist ".cargo" mkdir ".cargo"
> ".cargo\config.toml" echo # Automatisch von build.bat erzeugt - nicht einchecken.
>> ".cargo\config.toml" echo [build]
>> ".cargo\config.toml" echo rustflags = ['--remap-path-prefix=%USERPROFILE%=~', '--remap-path-prefix=%PROJECT_DIR%=flagpost']

echo.
echo  FlagPost wird gebaut ... beim ersten Mal dauert das einige Minuten.
echo.
cargo build --release
if errorlevel 1 goto :failed

copy /y "target\release\FlagPost.exe" "%~dp0FlagPost.exe" >nul
if errorlevel 1 goto :locked

echo.
echo  Fertig: %~dp0FlagPost.exe
echo  Doppelklick auf FlagPost.exe startet das Programm.
echo.
pause
exit /b 0

:no_cargo
echo.
echo  [Fehler] Rust wurde nicht gefunden.
echo  Installieren mit:  winget install --id Rustlang.Rustup -e
echo  Danach dieses Fenster schliessen und build.bat erneut starten.
echo.
pause
exit /b 1

:locked
echo.
echo  [Hinweis] FlagPost.exe laeuft noch und kann nicht ersetzt werden.
echo  Rechtsklick auf die Fahne - Beenden, dann build.bat erneut starten.
echo  Die neue Version liegt bereits unter target\release\FlagPost.exe
echo.
pause
exit /b 1

:failed
echo.
echo  [Fehler] Der Build ist fehlgeschlagen - siehe Meldungen oben.
echo.
pause
exit /b 1
