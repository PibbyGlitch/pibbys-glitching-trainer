@echo off
rem larp's own data folder (saves, settings), named so the trainer finds it too.
set "LARP_DATA_DIR=%LOCALAPPDATA%\larp\data"
if exist "%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64" set "LARP_DLSS_PATH=%LOCALAPPDATA%\victory\nvidia-sdk\Streamline\bin\x64"
set "LARP_NO_MODS=1"
set "LARP_SHADER_REPLACE=%~dp0target\shader-replace"
set "LARP_TRAINER_MENU=1"
set "LARP_DISPLAY_MODE=borderless"
set "LARP_PRELOAD_THREADS=high"
set "LARP_EXE=%~dp0target\release\larp.exe"
set "LARP_GAME_DIR=%~dp0.."
if exist "%~dp0game-dir.txt" set /p LARP_GAME_DIR=<"%~dp0game-dir.txt"
set "LARP_GAME=%LARP_GAME_DIR%\game_scarlett_master.exe"
set "LARP_LOGS=%LOCALAPPDATA%\larp\logs"
if not exist "%LARP_LOGS%" mkdir "%LARP_LOGS%"
for /f %%t in ('powershell.exe -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "LARP_LOG=%LARP_LOGS%\play-%%t.log"
if not exist "%LARP_EXE%" echo Run Build.cmd first. & pause & exit /b 1
rem The D3D12 runtime and DLSS from D3D12\ and dlss\ here (trainer\Install.cmd downloads them), put beside larp.exe.
for %%d in (D3D12 dlss) do if exist "%~dp0%%d" xcopy /d /e /i /q /y "%~dp0%%d" "%~dp0target\release\%%d" >nul
if not exist "%~dp0target\release\D3D12\D3D12Core.dll" echo No D3D12 runtime beside larp.exe: run trainer\Install.cmd to download it. & pause & exit /b 1
if not exist "%LARP_GAME%" echo Game not found at %LARP_GAME%. Run trainer\Install.cmd to find it. & pause & exit /b 1
echo Log: %LARP_LOG%
"%LARP_EXE%" run "%LARP_GAME%" --execute --console series-x 2>&1 | powershell.exe -NoProfile -Command "$input | Tee-Object -FilePath $env:LARP_LOG"
pause
