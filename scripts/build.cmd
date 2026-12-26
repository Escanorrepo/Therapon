@echo off
setlocal
rem 优先使用本机已装好的 E 盘工具链；换到别的机器时自动退回系统 PATH 里的
rem Rust / MSVC Build Tools，项目本身不依赖固定盘符。
set "ROOT=%~dp0.."
if exist "E:\VSBuildTools\VC\Auxiliary\Build\vcvars64.bat" call "E:\VSBuildTools\VC\Auxiliary\Build\vcvars64.bat" >nul
if exist "E:\Tools\rust\rustup" set "RUSTUP_HOME=E:\Tools\rust\rustup"
if exist "E:\Tools\rust\cargo" set "CARGO_HOME=E:\Tools\rust\cargo"
cd /d "%ROOT%"
cargo %*
set "EXITCODE=%ERRORLEVEL%"
endlocal & exit /b %EXITCODE%