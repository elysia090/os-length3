import DyadicRoots.Hasse
import DyadicRoots.Cubic
import DyadicRoots.DyadicAlgebra
import DyadicRoots.EffectiveDegree
import DyadicRoots.BitCost
import DyadicRoots.MonicDivision
import DyadicRoots.Characteristic
import DyadicRoots.AffineLifts
import DyadicRoots.Observation
import DyadicRoots.PaidExecution
import DyadicRoots.WeightedPaid
import DyadicRoots.ProjectedReplay
import DyadicRoots.BoundedByteStream
import DyadicRoots.FloorSum
import DyadicRoots.MovingWord
import DyadicRoots.WordArithmetic
import DyadicRoots.SymbolicTick
import DyadicRoots.SparseForm
import DyadicRoots.GuardIndex
import DyadicRoots.FirstNonzero
import DyadicRoots.RankTwo
import DyadicRoots.Multiwidth
import DyadicRoots.DispatchCost
import DyadicRoots.FundedPhases

/-! # Verified Sods observations and ordered execution cuts

This is the umbrella for the mathematical proof package. Read the arithmetic
and characteristic recurrence first, then the observation and guard modules,
the paid execution model, and the funded phase bounds. The scope and the
check command are described in ../PROOF.md.
-/
