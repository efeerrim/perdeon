# Lint and simulation image for scripts/rescue/perdeon-rescue.ps1. See run-in-container.sh.
FROM mcr.microsoft.com/powershell:7.4-ubuntu-22.04

RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc libc6-dev unzip

SHELL ["pwsh", "-NoProfile", "-Command", "$ErrorActionPreference = 'Stop';"]

RUN Install-Module PSScriptAnalyzer -RequiredVersion 1.22.0 -Scope AllUsers -Force

# .NET Framework 4.6.2 reference assemblies (what Windows 10 1607 ships), so the embedded C# is
# checked against the API surface Windows PowerShell 5.1 really has.
RUN Invoke-WebRequest -OutFile /opt/ref.zip -Uri https://www.nuget.org/api/v2/package/Microsoft.NETFramework.ReferenceAssemblies.net462/1.0.3; \
    unzip -q -j /opt/ref.zip 'build/.NETFramework/v4.6.2/mscorlib.dll' 'build/.NETFramework/v4.6.2/System.dll' 'build/.NETFramework/v4.6.2/System.Core.dll' -d /opt/net462
