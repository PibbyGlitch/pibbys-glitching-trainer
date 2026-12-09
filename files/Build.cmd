@echo off
rem Pibbys Glitching Trainer: builds the release exe through Build.ps1. The game must be closed.
rem Build.cmd -Demo shows the progress line without compiling (-DemoFail: a failed build).
rem -NoPause skips the closing keypress.
setlocal
title Pibbys Glitching Trainer
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0Build.ps1" %*
exit /b %ERRORLEVEL%
