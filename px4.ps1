#Requires -Version 5.1
# PowerShell equivalent of px4.sh, since PowerShell cannot execute .sh files.
# Start PX4 + Gazebo with the home position of a Bevy world.
#
#   .\px4.ps1 <world> [world options]             e.g. .\px4.ps1 suas_2026
#   .\px4.ps1 --prebuilt <world> [world options]  use the published image
#
# The bash version uses `exec`, so its environment dies with the process. A
# PowerShell script shares the caller's process, so env vars and the working
# directory are snapshotted and restored to keep them scoped to this run.
$ErrorActionPreference = 'Stop'

$saved = @{}
$status = 1

$compose = 'gazebo/compose.px4.yaml'
$world_args = $args
$prebuilt = $args.Count -gt 0 -and $args[0] -eq '--prebuilt'
if ($prebuilt) {
    $compose = 'gazebo/compose.px4.prebuilt.yaml'
    $world_args = @($args | Select-Object -Skip 1)
}

Push-Location $PSScriptRoot
try {
    $status = 0
    if ($prebuilt) {
        # Fetch the newest published image; without a network, use the one already here.
        & docker compose -f $compose pull
        if ($LASTEXITCODE -ne 0) {
            $image = 'ghcr.io/buckeyevertical/bv-simulator:latest'
            # Windows PowerShell turns redirected native stderr into errors, which 'Stop' would throw.
            $ErrorActionPreference = 'Continue'
            & docker image inspect $image *> $null
            $found = $LASTEXITCODE -eq 0
            $ErrorActionPreference = 'Stop'
            if ($found) {
                Write-Host 'Could not pull the simulator image; using the local copy'
            }
            else {
                Write-Host "Could not download $image and there is no local copy."
                Write-Host 'Check your network, or build the image locally and run without --prebuilt.'
                $status = 1
            }
        }
    }

    if ($status -eq 0) {
        # The world knows its home; ask it rather than keeping a second copy here.
        $home_lines = & cargo run --release --quiet -- @world_args --px4-home
        $status = $LASTEXITCODE
    }
    if ($status -eq 0) {
        foreach ($line in $home_lines) {
            $pair = $line.Split('=', 2)
            if ($pair.Count -ne 2) { throw "Unexpected PX4 home line: $line" }

            $key = $pair[0].Trim()
            $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
            [Environment]::SetEnvironmentVariable($key, $pair[1].Trim(), 'Process')
        }
        Write-Host "PX4 home: $env:PX4_HOME_LAT, $env:PX4_HOME_LON (alt $env:PX4_HOME_ALT)"

        & docker compose -f $compose up
        $status = $LASTEXITCODE
    }
}
finally {
    foreach ($key in $saved.Keys) {
        [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process')
    }
    Pop-Location
}

exit $status
