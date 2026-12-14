@echo off
setlocal
rem Abre o Aether em modo de desenvolvimento.
rem Antes, encerra o que sobrou de uma execucao anterior: o app (aether.exe), o
rem Vite e qualquer Node deste projeto, e quem estiver segurando a porta 5173.
rem So mexe em processos do Aether: o VS Code e outros Node da maquina ficam.

cd /d "%~dp0"
title Aether

echo.
echo  Encerrando processos antigos do Aether...
powershell -NoProfile -ExecutionPolicy Bypass -Command "$raiz = (Get-Location).Path; Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'aether.exe' -or $_.Name -eq 'engine-probe.exe' -or ($_.Name -eq 'node.exe' -and $_.CommandLine -like ('*' + $raiz + '\node_modules*')) } | ForEach-Object { Write-Host ('   parando ' + $_.Name + ' (PID ' + $_.ProcessId + ')'); Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }; Get-NetTCPConnection -LocalPort 5173 -State Listen -ErrorAction SilentlyContinue | ForEach-Object { Write-Host ('   liberando a porta 5173 (PID ' + $_.OwningProcess + ')'); Stop-Process -Id $_.OwningProcess -Force -ErrorAction SilentlyContinue }"

where npm >nul 2>nul
if errorlevel 1 (
  echo.
  echo  O Node.js nao esta instalado ^(npm nao encontrado^). Instale em https://nodejs.org
  pause
  exit /b 1
)

if not exist "node_modules" (
  echo.
  echo  Instalando dependencias ^(so na primeira vez^)...
  call npm install
  if errorlevel 1 (
    echo  Falhou ao instalar as dependencias.
    pause
    exit /b 1
  )
)

echo.
echo  Abrindo o Aether... ^(a primeira compilacao pode levar alguns minutos^)
echo.
call npm run tauri dev
if errorlevel 1 (
  echo.
  echo  O Aether fechou com erro. Veja as mensagens acima.
  pause
)
endlocal
