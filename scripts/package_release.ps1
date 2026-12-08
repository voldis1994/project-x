$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force -Path dist/project-x | Out-Null
cargo build --release -p projectx-core
Copy-Item target/release/projectx.exe dist/project-x/
<<<<<<< HEAD
Copy-Item INSTALL.bat,START.bat,STOP.bat,TEST.bat,OPEN_WORKSPACE.bat,FETCH_MODEL.bat,README.md dist/project-x/
=======
Copy-Item INSTALL.bat,START.bat,STOP.bat,TEST.bat,OPEN_WORKSPACE.bat,README.md dist/project-x/
>>>>>>> origin/main
Copy-Item -Recurse config,ai_worker dist/project-x/
Compress-Archive -Path dist/project-x/* -DestinationPath dist/project-x-windows-x64.zip -Force
Write-Host "Wrote dist/project-x-windows-x64.zip"
