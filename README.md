# Street Fighter EX3 disc converter

Reads the files of a **Street Fighter EX3** disc for the PlayStation 2 (USA, SLUS-20130), for [OpenKumite](https://github.com/openkumite/openkumite). [ok_sfex3_pak_builder](https://github.com/openkumite/ok_sfex3_pak_builder) makes the game's pak with it.

There is nothing of the game in this repository. Bring your own disc, and keep what is read from it to yourself.

## Use

```sh
cargo run --release --locked -- "Street Fighter EX3 (USA).cue" out
```

The disc's image can be a `.cue` with its `.bin`, an `.iso`, a `.chd` or a `.zip` of one. The new folder `out` then has

- `tables.bin`: the tables that the game's program (`SLUS_201.30`) keeps its moves, commands, skeletons and damage in, from address 0x306f80 on; none of its code,
- `disc/`: the 582 files of its archive under their own names: `pl/` and `p00/`… (fighters), `stg/` (stages), `tga/` (pictures), `snd/` (sounds), `zmus/` (music), `finish/`.

The files are as they are on the disc; none is converted into another format.

## The archive

`PS2.DAT` has all files one after the other, each from a sector's start. `ARIKA.DAT` lists them. Its first 16 bytes, `ARIKA-SFEX3!!!!!`, are a key. Each byte after them has its two halves exchanged and all bits inverted; the key's byte of its place, modulo 16, is then taken off. From byte 32 on, each 32 bytes are one file, until the filling of `@` begins:

| Bytes | |
|---|---|
| 0–19 | its name with its folder, ended by a 0 |
| 20–23 | its first sector, counted from the disc's start |
| 24–27 | how many sectors it has |
| 28–31 | its size in bytes |

## Development

`sh check.sh` runs every check. The tests make their own data and need no disc.

Not affiliated with Capcom or Arika. The game's names and contents belong to their owners.
