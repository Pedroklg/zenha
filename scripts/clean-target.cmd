@echo off
rem Apaga do target o cache incremental sem uso ha dias (padrao 7).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0clean-target.ps1" %*
