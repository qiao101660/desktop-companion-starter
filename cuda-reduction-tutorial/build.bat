@echo off
rem ============================================================
rem  build.bat - build the CUDA reduction tutorial (reduce_sum.cu)
rem
rem  Why this script? nvcc needs a host C++ compiler (cl.exe) which
rem  is NOT on PATH by default. vcvars64.bat sets up the whole MSVC
rem  toolchain (cl.exe / link.exe / Windows SDK) inside this console.
rem ============================================================

rem Why 2019 BuildTools and NOT the VS 18 Community default?
rem   CUDA 12.9's nvcc only supports MSVC 2017~2022. VS 18's default
rem   toolset (14.51) is too new and nvcc rejects it with
rem   "unsupported Microsoft Visual Studio version".
rem   VS 2019 BuildTools (MSVC 14.29) is a supported combination.
set "VSVARS64=C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat"

call "%VSVARS64%" >nul
if errorlevel 1 ( echo [build.bat] vcvars64.bat not found or failed & exit /b 1 )

rem %~dp0 = directory of this .bat (works no matter where you run it from)
cd /d "%~dp0"

rem -O3          : aggressive optimization (device + host)
rem -arch=sm_86  : target Ampere (RTX 30 series). 3070 Ti Laptop = sm_86
rem -Xcompiler /utf-8 : source file is UTF-8 (we have Chinese comments)
nvcc -O3 -arch=sm_86 -Xcompiler /utf-8 -o reduce_sum.exe reduce_sum.cu
if errorlevel 1 ( echo BUILD FAILED & exit /b 1 )

nvcc -O3 -arch=sm_86 -Xcompiler /utf-8 -o broken_demo.exe broken_demo.cu
if errorlevel 1 ( echo BUILD FAILED & exit /b 1 )

echo BUILD OK: reduce_sum.exe, broken_demo.exe
