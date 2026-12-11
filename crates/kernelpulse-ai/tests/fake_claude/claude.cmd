@echo off
rem Fake `claude` CLI for tests (Windows). Mirrors the `claude` sh script.
setlocal
set "D=%~dp0"
set /p MODE=<"%D%mode"
echo %* > "%D%args"
cd > "%D%cwd"
if exist system.txt copy /y system.txt "%D%system" >nul
if "%1"=="--version" (
  echo 9.9.9 ^(Claude Code^)
  exit /b 0
)
if "%MODE%"=="success" (
  more > "%D%stdin"
  echo {"type":"result","subtype":"success","is_error":false,"result":"hello report","usage":{"input_tokens":3,"output_tokens":5},"modelUsage":{"claude-fake-1":{"inputTokens":3}}}
  exit /b 0
)
if "%MODE%"=="fail" (
  echo boom: cannot read C:\Users\alice\secret\config 1>&2
  exit /b 3
)
if "%MODE%"=="hang" (
  ping -n 60 127.0.0.1 >nul
)
