$ErrorActionPreference = 'Stop'

# No uninstall script: Chocolatey runs LightLine's own uninstaller.
$packageArgs = @{
  packageName    = $env:ChocolateyPackageName
  fileType       = 'exe'
  url64bit       = 'https://github.com/mehmoodulhaq570/LightLine/releases/download/v__VERSION__/lightline-setup.exe'
  checksum64     = '__SHA256__'
  checksumType64 = 'sha256'
  softwareName   = 'LightLine'
  # /ALLUSERS: Chocolatey runs as administrator, whose account may not be the user's.
  silentArgs     = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /ALLUSERS'
  validExitCodes = @(0)
}

Install-ChocolateyPackage @packageArgs
