# Forward a local into its stack uses

The loaded Wasm remains unchanged. Within a basic block, a typed
`local.get s` assigns the value of private local `s` to an operand-stack
slot `d`. Forward uses of `d` to `s` instead if all three checks pass:

1. No other predecessor can enter the rewritten window.
2. The source local stays unchanged before each rewritten read. A final
   use can overwrite either slot; reads happen first in this machine.
3. The old value in the destination is dead on every exit, or the last
   instruction redefines the destination. The virtual function return
   reads its result slot and is included in liveness.

If a check fails, execute the ordinary `local.get` unchanged. Nothing is
guessed from a past execution or optimized across a control-flow join.
[The shared pass](frame_copies.py) only removes reads of stack slots, adds
reads of locals, and keeps the CFG and its local writes. Thus the original
stack liveness is conservative across successive deletions. The same
[finite-graph liveness](frame_flow.py) underlies frame initialization.

[`proof/CopyWindow.lean`](proof/CopyWindow.lean) proves that deleting the
copy and redirecting these reads preserves observable effects, committed
values except the dead slot, and whether execution halts. The CFG checks
supply the window premises; [the entry-liveness proof](proof/FrameInit.lean)
covers the meaning of agreement on successor-live slots. These are local
semantic arguments, not a formal proof of the parser or complete backend.

Both offline verifiers execute the original Wasm with their independent
model and compare the RTL's fresh PC trace to its exact projection.
The emitted-only offset list is checked against opcode `0x20` in the
original bytes. None of these validation traces is input to the RTL.
Run the directed guard and 4,096 generated graph tests with
`python3 -B -m unittest discover -s test -p 'test_*.py'`.

| Workload | Original clocks | Zero pruning only | Both passes | Original PC records | Retained PC records |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Cozaic](cozaic/README.md), `compiler_run` | 55,285 | 54,529 | 43,096 | 16,525 | 12,714 |
| [Sods](sods/README.md), all four ABI calls | 13,643,850 | 13,286,615 | 9,814,814 | 3,949,468 | 2,792,201 |

Each eliminated copy removes a frame read, a frame write, and three
scheduled clocks. The instruction ROM shrinks from 162,709 to 129,198
entries for Cozaic and from 332,609 to 233,273 for Sods; fields, frame
capacity, RTL and its 1R1W port pairs stay the same. Linear-memory and
return-context traffic, output bytes and the entire final linear memory
agree. These are simulated clocks at a fixed original-PC denominator,
not a new MHz or general performance claim.
