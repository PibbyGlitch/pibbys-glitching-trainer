@echo off
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Trainer.ps1" -Do install %*
exit /b %ERRORLEVEL%
