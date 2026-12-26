@echo off
setlocal
chcp 65001 >nul
title Perdeon - Ekran kurtarma
pushd "%~dp0" || exit /b 1
set "RESCUE="%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "rescue\perdeon-rescue.ps1""

echo.
echo   Perdeon - Ekran kurtarma
echo   Ekranlar test öncesindeki düzene döndürülüyor. Birkaç saniye sürebilir.
echo.

if exist "rescue\perdeon-rescue.ps1" goto restore
echo   Kurtarma dosyası bulunamadı.
echo   ZIP dosyasına sağ tıklayıp "Tümünü ayıkla" deyin, sonra ayıklanan klasörden açın.
echo   Ekranları elle açmak için: Windows tuşu + P, sonra "Genişlet".
set "RESULT=1"
goto end

rem First the exact saved layout. When there is none, or it cannot be applied, every display is
rem switched on; the exact layout is then tried once more, because emergency also stops a leftover
rem test daemon that may have blocked the first attempt.
:restore
%RESCUE% -Action restore
if "%ERRORLEVEL%"=="0" goto restored
echo.
echo   Kayıtlı düzen uygulanamadı; bütün ekranlar açılıyor.
echo.
%RESCUE% -Action emergency
set "RESULT=%ERRORLEVEL%"
if "%RESULT%"=="0" %RESCUE% -Action restore >nul 2>&1
goto end

:restored
set "RESULT=0"

:end
popd
echo.
if not defined PERDEON_KIT_NO_PAUSE pause
exit /b %RESULT%
