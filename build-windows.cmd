@echo off
setlocal
pushd "%~dp0" || exit /b 1
cargo build --release --locked --target x86_64-pc-windows-gnu -p chromink-ui
if errorlevel 1 goto fail
if not exist "target\release\" mkdir "target\release"
copy /Y /B "target\x86_64-pc-windows-gnu\release\Chromink.exe" "target\release\Chromink-Windows-x64.exe" >nul
if errorlevel 1 goto fail
copy /Y /B "docs\THIRD_PARTY_NOTICES.txt" "target\release\THIRD_PARTY_NOTICES.txt" >nul
if errorlevel 1 goto fail
popd
echo "%~dp0target\release\Chromink-Windows-x64.exe"
exit /b 0

:fail
popd
exit /b 1
