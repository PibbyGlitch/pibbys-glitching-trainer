@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Trainer.ps1" -Do update-trainer %*
exit /b %ERRORLEVEL%
