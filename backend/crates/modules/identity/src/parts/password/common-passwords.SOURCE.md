# Common passwords

`common-passwords.bin` holds the first 8 bytes of the SHA-256 of each entry
of the 100,000 most common passwords, after NFC and lower-casing, sorted as
byte strings (100,000 × 8 bytes). The policy binary-searches it.

Source: SecLists (danielmiessler/SecLists), commit
`879c3d8bc9d0740f002b1ceccebce66a195aa2b1`, file
`Passwords/Common-Credentials/xato-net-10-million-passwords-100000.txt`
(the list the spec names `10-million-password-list-top-100000.txt`; upstream
renamed it). Licence: MIT, in `common-passwords.LICENSE` beside the list.
