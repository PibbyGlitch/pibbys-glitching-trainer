@echo off
set "LARP_CACHE_DIR=%~dp0..\Larp-home\cache"
set "LARP_DATA_DIR=%~dp0..\Larp-home\data"
if exist "%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64" set "LARP_DLSS_PATH=%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64"
set "LARP_NO_MODS=1"
set "LARP_SHADER_REPLACE=%~dp0target\shader-replace"
set "LARP_TRAINER_MENU=1"
set "LARP_DISPLAY_MODE=windowed"
set "LARP_PRELOAD_THREADS=high"
if not exist "%~dp0..\Larp-home\logs" mkdir "%~dp0..\Larp-home\logs"
if not exist "%~dp0..\Larp-home\data" mkdir "%~dp0..\Larp-home\data"
set "LARP_EXE=%~dp0target\release\larp.exe"
set "LARP_GAME=%~dp0..\game_scarlett_master.exe"
set "LARP_LOGS=%~dp0..\Larp-home\logs"
for /f %%t in ('powershell.exe -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "LARP_LOG=%LARP_LOGS%\play-%%t.log"
if not exist "%LARP_EXE%" echo Run Build.cmd first. & pause & exit /b 1
if not exist "%LARP_GAME%" echo Put game_scarlett_master.exe in the folder above this one. & pause & exit /b 1
echo Log: %LARP_LOG%
"%LARP_EXE%" run "%LARP_GAME%" --execute --console series-x 2>&1 | powershell.exe -NoProfile -Command "$input | Tee-Object -FilePath $env:LARP_LOG"
pause
