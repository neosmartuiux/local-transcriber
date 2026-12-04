# Dot-source before building:  . .\build-env.ps1
$vk = Get-ChildItem C:\VulkanSDK -Directory | Sort-Object Name | Select-Object -Last 1 -ExpandProperty FullName
$env:VULKAN_SDK    = $vk
# bindgen 0.71 (used by whisper-rs-sys) mis-parses headers with LLVM 23 -> use LLVM 18
$env:LIBCLANG_PATH = "C:\LLVM18\bin"
$env:PATH = "C:\Program Files\CMake\bin;C:\LLVM18\bin;$vk\Bin;$env:PATH"
Write-Host "Build env ready (Vulkan SDK: $vk)"
