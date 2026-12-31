# What only this app has, for try.ps1. $theirs is the folder of the copy from GitHub, and $own the one that belongs to the package.

function Copied($words) { [bool](Parts | Where-Object { $_.Current.Name -like "*$words*" }) }

function First {
    Set-Clipboard 'Table for four at seven'
    Start-Sleep 2
    Check 'a copy shows up' (Copied 'Table for four at seven')
    Photo '1 first copy'
}

# What isn't pinned goes at the first start after signing in, and only then.
function Before { Set-Content "$theirs\settings.json" '{"clear_restart": true, "ignore": [], "paused": false}' -NoNewline }

function OpenSettings { Check 'opens the settings' (Press 'Settings') }

function Change {
    Set-Clipboard 'The good camera and sunscreen'
    Start-Sleep 2
}

function After {
    Check 'a copy is still there after starting again' (Copied 'The good camera and sunscreen')
    $history = [Text.Encoding]::Unicode.GetString([IO.File]::ReadAllBytes("$theirs\clips.dat")) + [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes("$theirs\clips.dat"))
    Check 'and cannot be read in the file' ($history -notlike '*good camera*')
}
