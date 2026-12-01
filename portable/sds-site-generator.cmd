@echo off
setlocal DisableDelayedExpansion
set "machine=%PROCESSOR_ARCHITECTURE%"
if defined PROCESSOR_ARCHITEW6432 set "machine=%PROCESSOR_ARCHITEW6432%"
if /i "%machine%"=="ARM64" goto arm64
if /i "%machine%"=="AMD64" goto x64
>&2 echo Unsupported architecture: %machine%. Supported: Windows on x64 or ARM64.
exit /b 1
:arm64
set "arch=arm64"
goto launch
:x64
set "arch=x64"
:launch
set "binary=%~dp0native\win32-%arch%\sds-site-generator.exe"
if exist "%binary%" goto run
>&2 echo Missing portable binary: "%binary%". Extract the complete portable archive.
exit /b 1
:run
"%binary%" %*
exit /b %errorlevel%
