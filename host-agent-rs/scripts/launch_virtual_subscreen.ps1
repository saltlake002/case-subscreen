$ErrorActionPreference = 'Stop'
$exe = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'CaseSubscreen\case-subscreen-agent.exe'
Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -ArgumentList '--open-screen' -Verb RunAs
