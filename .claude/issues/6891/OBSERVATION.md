# #6891 — Prospector Saloon door candidates

The base master `FalloutNV.esm` binds VCG02 stage 10 to
`SunnyREF.evp`. `VCG02SunnyTravelOutside` (`0010A216`) uses a Near
Reference location at `VCG02SunnyOutsideMarkerREF` (`0010A201`), radius
0. Sunny's editor start (`00104E85`) is in the saloon (`00106185`).
All four linked doors reach `WastelandNV` in one hop and are named in
the master's `NAVI` door links.

Distances use Sunny's editor start, each exterior door's return `XTEL`
as the interior approach, and the outbound `XTEL` as the exterior
landing. They are straight-line legs in Bethesda units.

| Interior door | Exterior partner | Start to approach | Landing to target | Sum |
|---|---|---:|---:|---:|
| `0010618E` | `0010636F` (`ProspectorSaloonDoor`) | 343.26 | 2,432.47 | 2,775.73 |
| `00108BC7` | `0010AEDC` | 906.28 | 2,584.03 | 3,490.30 |
| `00107C78` | `00106372` | 988.08 | 1,366.65 | 2,354.73 |
| `00108BD6` | `0010901D` | 1,013.33 | 1,353.01 | 2,366.34 |

At the editor start, the current ByroRedux rule selects `0010618E`.
Minimizing the sum of the two straight-line legs would select `00107C78`.
The original game's navmesh path lengths and Sunny's starting position
after the dialogue can differ from these inputs. Record her position
when the package starts and identify the door she actually uses.

The Steam build stopped at Steam sign-in in the test environment. The
original New Vegas door choice remains unobserved.
