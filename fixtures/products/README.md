# Three products made by an agent

An agent designed these products from a request in words and an empty project. It used only the MCP tools of Isogaze. See [Modelling a part with an agent](../../docs/agent/modelling.md).

| File | Content |
| --- | --- |
| `request.txt` | The request in words |
| `requirements.json` | The limits, written before the first solve and never changed |
| `setup.json` | The load case, the places of loads and supports, and the zone around the supports that is not judged |
| `record/calls.jsonl` | Every call and every answer, in order, with the failures |
| `record/N.json` | Iteration N as the draft recorded it |


The agent was Claude Opus 5.6 in the role of the designer. It ran on 25 December 2026 on a computer with 8 GB of memory, where one solve got 490 to 620 MiB. The budget of each draft was 32 iterations and 1,800 s of solve time.

Isogaze itself was still being built during these runs. Several early failures are faults of Isogaze that the runs brought to light. Later iterations ran with the corrected program, so the records do not come from one version.

## Bracket

The request asks for the lightest bracket that holds 50 kg.

| Iteration | Change | Stress, 92 MPa allowed | Sag, 0.3 mm allowed | Mass |
| ---: | --- | ---: | ---: | ---: |
| 5 | Plate and flat arm | 439.0 MPa | 6.06 mm | 71.9 g |
| 8 | Narrower arm with a rib, joint rounded | 144.0 MPa | 0.501 mm | 75.3 g |
| 9 | Rib ends in a step beside the hole, plate 5 mm | 99.8 MPa | 0.354 mm | 87.9 g |
| 10 | Arm 5 mm, rib deeper | 86.3 MPa | 0.268 mm | 92.7 g |
| 11 | Waist in the plate, rounding 4 mm | 81.3 MPa | 0.268 mm | 84.5 g |
| 12 | Rib 3 mm, arm narrower in its middle | 82.4 MPa | 0.292 mm | 78.1 g |

Iterations 10 to 12 meet every requirement. Iterations 0 and 1 failed on a feature name with a hyphen, 3 and 6 on distorted cells, 4 on the solver input, and 7 on memory.

![First shape and its stress](pictures/bracket-5.png)

![Shape of iteration 12 and its stress](pictures/bracket-12.png)

## Enclosure

An assembly of a base, a lid, a fan and a board, joined by mates. Iteration 9 is the proposal.

| Quantity | Result | Allowed |
| --- | ---: | ---: |
| Stress | 3.1 MPa | 22.5 MPa |
| Movement of the lid | 0.71 mm | 1.5 mm |
| Mass | 204 g | 300 g |

- The first design had walls of 2 mm and 138 g. No mesh for it fitted into the memory, so the walls became 3 mm. The mass comes from the limit of the computer, not from the load.
- The fan opening became 30 mm instead of 36 mm, and feet and posts became square, because the thin round places had no good mesh.
- The screw holes of the board are left out of the solved shape.
- A solve with cells of 4.5 mm ran out of memory. The effect of the mesh size on this result is not known. The proposal says so.

![Stress of the enclosure](pictures/enclosure-8.png)
