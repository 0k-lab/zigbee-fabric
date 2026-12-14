# Silicon Labs radio projects

Stage a project from Simplicity SDK 2025.6.3 into an empty build directory.
The following example selects the SLZB-06Mg24U IM48 profile.

```sh
python3 -B firmware/silabs-rcp/stage-slzb-mg24-rcp.py im48-u "$SISDK" build/radio-u
```

[MG24 staging](stage-slzb-mg24-rcp.py) and [MG21 staging](stage-smhub-mg21.py)
share [volatile NVM](smhub-volatile-nvm.c). The [MG24 verifier](verify-slzb-mg24-rcp.py)
checks CRC, application address ranges and round trips for all three
generated profiles. Run it from the root with Python assertions enabled
after generating the release S-records, GBLs and extracted S-records.
See the [verification record](../../docs/evidence/monorepo.md) for the
tested SDK and board profiles.

These are offline tools. The project files and generated images stay local.
