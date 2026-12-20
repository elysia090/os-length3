-- 単一ファイル版。Lean 4.37.0 で、このファイルだけを置いて lean DyadicRoots.lean を実行する。
/-!
# DyadicRoots　分岐と代入から実行する

入力はプログラム p、予算 B、初期状態 x。意味は run (Machine.step p) B x。
Machine.runFast_eq は、この値を変えずに同じ枝の反復をまとめられることを示す。
観測するのは状態、停止理由、課金数、完了数、出力列。予算は半開区間 [0,B)。

整数多項式を直接扱う入口は build。係数は低次から、幅 w の法は 2^w。
原典は elysia090/os-length3 の a15554a と b0b8b21、ricebox/sods/proof。
有限差分、実行の合成、射影などの証明を一部再利用した。依存は Init のみ。
-/

-- First
namespace Dyadic
/-! ## 最小解の選択
none は解なし。二分木、位相、複数ガードは同じ三操作で合成する。
-/
structure First (P : Nat → Prop) (a : Option Nat) : Prop where
  sound : ∀ i, a = some i → P i
  least : ∀ i, P i → ∃ j, a = some j ∧ j ≤ i
def earlier : Option Nat → Option Nat → Option Nat
  | none, b => b
  | a, none => a
  | some i, some j => some (min i j)
def clip (B : Nat) (a : Option Nat) : Option Nat := a.filter (· < B)
def select (seek : α → Option Nat) : List α → Option Nat
  | [] => none
  | g :: gs => earlier (seek g) (select seek gs)

namespace First
variable {P Q : Nat → Prop} {a b : Option Nat}
theorem congr (h : First P a) (e : ∀ j, P j ↔ Q j) : First Q a :=
  ⟨fun i hi => (e i).mp (h.sound i hi), fun i hi => h.least i ((e i).mpr hi)⟩
theorem unique (ha : First P a) (hb : First P b) : a = b := by
  cases a <;> cases b <;> grind [First]
theorem union (ha : First P a) (hb : First Q b) : First (fun j => P j ∨ Q j) (earlier a b) := by
  cases a <;> cases b <;> constructor <;> simp only [earlier] <;> grind [First]
theorem map (h : First P a) (f : Nat → Nat) (mono : ∀ i j, i ≤ j → f i ≤ f j) :
    First (fun k => ∃ i, k = f i ∧ P i) (a.map f) := by
  constructor
  · intro k hk
    obtain ⟨i, hi, rfl⟩ := Option.map_eq_some_iff.mp hk
    exact ⟨i, rfl, h.sound _ hi⟩
  · rintro k ⟨i, rfl, hi⟩
    obtain ⟨j, hj, le⟩ := h.least _ hi
    exact ⟨f j, by rw [hj]; rfl, mono _ _ le⟩

theorem bounded (h : First P a) (B : Nat) : First (fun j => j < B ∧ P j) (clip B a) := by
  constructor
  · intro i hi
    obtain ⟨ha, lt⟩ := Option.filter_eq_some_iff.mp hi
    exact ⟨of_decide_eq_true lt, h.sound _ ha⟩
  · rintro i ⟨lt, hi⟩
    obtain ⟨j, hj, le⟩ := h.least _ hi
    exact ⟨j, Option.filter_eq_some_iff.mpr ⟨hj, decide_eq_true (by omega)⟩, le⟩

theorem select_ok {F : α → Nat → Prop} {seek : α → Option Nat} (gs : List α)
    (ok : ∀ g ∈ gs, First (F g) (seek g)) : First (fun k => ∃ g ∈ gs, F g k) (select seek gs) := by
  induction gs with
  | nil => constructor <;> simp [select]
  | cons g gs ih =>
    have rest := ih (fun j hj => ok j (by simp [hj]))
    apply ((ok g (by simp)).union rest).congr
    intro j
    simp [or_and_right, exists_or]

theorem quiet {B : Nat} (h : First (fun j => j < B ∧ P j) a) :
    a.getD B ≤ B ∧ ∀ j, j < a.getD B → ¬ P j := by
  cases a with
  | none =>
    refine ⟨Nat.le_refl _, fun j lt hj => ?_⟩
    obtain ⟨_, impossible, _⟩ := h.least j ⟨lt, hj⟩
    contradiction
  | some k =>
    have hk := (h.sound k rfl).1
    refine ⟨Nat.le_of_lt hk, fun j lt hj => ?_⟩
    change j < k at lt
    obtain ⟨i, e, le⟩ := h.least j ⟨by omega, hj⟩
    cases e
    omega
end First
end Dyadic

-- Execution
namespace Dyadic
/-! ## 一歩と有限予算
プログラムの一歩は S → Tick S E R。停止を試したときは課金しないこともある。
-/

inductive Tick (S : Type u) (E : Type v) (Stop : Type w) where
  | next (state : S) (retired : Bool) (effects : List E)
  | stopped (state : S) (why : Stop) (charged retired : Bool) (effects : List E)
  deriving Repr, DecidableEq
structure Cut (S : Type u) (E : Type v) (Reason : Type w) where
  state : S
  stop : Option Reason
  paid : Nat
  retired : Nat
  effects : List E
  deriving Repr, DecidableEq
def Cut.empty (s : S) : Cut S E Reason := ⟨s, none, 0, 0, []⟩
def Cut.before (trace : List E) (paid retired : Nat) (afterCut : Cut S E Reason) : Cut S E Reason :=
  ⟨afterCut.state, afterCut.stop, paid + afterCut.paid,
    retired + afterCut.retired, trace ++ afterCut.effects⟩
def run (step : S → Tick S E Reason) : Nat → S → Cut S E Reason
  | 0, s => .empty s
  | fuel+1, s =>
    match step s with
    | .next t retired trace => (run step fuel t).before trace 1 retired.toNat
    | .stopped t why charged retired trace => ⟨t, some why, charged.toNat, retired.toNat, trace⟩
theorem empty_budget (step : S → Tick S E Reason) (s : S) :
    run step 0 s = ⟨s, none, 0, 0, []⟩ := rfl

def continuation (step : S → Tick S E Reason) (b : Nat) (a : Cut S E Reason) : Cut S E Reason :=
  match a.stop with
  | some _ => a
  | none => (run step b a.state).before a.effects a.paid a.retired
theorem restart_at_paid_cut (step : S → Tick S E Reason) (a b : Nat) (s : S) :
    run step (a+b) s = continuation step b (run step a s) := by
  induction a generalizing s with
  | zero => simp [run, continuation, Cut.empty, Cut.before, Nat.zero_add]
  | succ a ih =>
    rw [Nat.succ_add]
    simp only [run]
    cases step s with
    | stopped t why charged retired trace => rfl
    | next t retired trace =>
      change (run step (a+b) t).before trace 1 retired.toNat =
        continuation step b ((run step a t).before trace 1 retired.toNat)
      rw [ih]
      unfold continuation
      cases stop : (run step a t).stop with
      | none => simp only [Cut.before, stop, Nat.add_assoc, List.append_assoc]
      | some why => simp only [Cut.before, stop]

/-! ### 同じ Cut で一歩と長い区間を合成する
プログラムは S → Tick S E R。命令位置やスタックも S に含める。
未停止の区間 c の次に一歩実行するので、c が空でも残り予算は必ず減る。
-/

/-- 区間を代入できる条件。途中の分岐、完了数、出力の有無は問わない。 -/
def Prefix (step : S → Tick S E R) (n : Nat) (x : S) (c : Cut S E R) :=
  c.paid ≤ n ∧ c.stop = none ∧ run step c.paid x = c
theorem Prefix.empty (step : S → Tick S E R) (n : Nat) (x : S) :
    Prefix step n x (.empty x) := ⟨Nat.zero_le _,rfl,rfl⟩
theorem Prefix.resume {step : S → Tick S E R} {n : Nat} {x : S} {c : Cut S E R}
    (h : Prefix step n x c) : continuation step (n-c.paid) c = run step n x := by
  conv => rhs; rw [← Nat.add_sub_of_le h.1, restart_at_paid_cut, h.2.2]

/-- 同一世代の依存を一つにまとめる。出現順や重複数に依存しない検査に限る。 -/
theorem cover_iff {K : Type u} (valid : K → Prop) (a b c : List K)
    (keys : ∀ k, k ∈ c ↔ k ∈ a ∨ k ∈ b) :
    (∀ k ∈ c, valid k) ↔ (∀ k ∈ a, valid k) ∧ (∀ k ∈ b, valid k) := by
  constructor
  · exact fun f => ⟨fun k h => f k ((keys k).mpr (.inl h)), fun k h => f k ((keys k).mpr (.inr h))⟩
  · exact fun ⟨l,r⟩ k h => ((keys k).mp h).elim (l k) (r k)

/-- 右区間が左の終状態から始まり、残り予算内なら、結合結果も同じ Prefix になる。 -/
theorem Prefix.join {step : S → Tick S E R} {n : Nat} {x : S} {a b : Cut S E R}
    (left : Prefix step n x a) (right : Prefix step (n-a.paid) a.state b) :
    Prefix step n x (b.before a.effects a.paid a.retired) := by
  obtain ⟨la,go,ra⟩ := left
  obtain ⟨lb,stop,rb⟩ := right
  refine ⟨show a.paid + b.paid ≤ n by omega,stop,?_⟩
  change run step (a.paid + b.paid) x = _
  rw [restart_at_paid_cut, ra, continuation, go]
  exact congrArg (Cut.before a.effects a.paid a.retired) rb

theorem Cut.before_assoc (x y z : Cut S E R) :
    (z.before y.effects y.paid y.retired).before x.effects x.paid x.retired =
      z.before (x.effects ++ y.effects) (x.paid + y.paid) (x.retired + y.retired) := by
  simp only [Cut.before, Nat.add_assoc, List.append_assoc]


/-- 最初の命中を含まない区間だけを置き換える。一歩伸ばす式だけを示せばよい。 -/
theorem First.prefix {step : S → Tick S E R} {n : Nat} {P : Nat → Prop} {a : Option Nat}
    (h : First (fun i => i<n ∧ P i) a) (x : S) (c : Nat → Cut S E R) (init : c 0 = .empty x)
    (more : ∀ i, ¬P i → (c (i+1)).stop = none ∧ c (i+1) = continuation step 1 (c i)) :
    Prefix step n x (c (a.getD n)) := by
  obtain ⟨le,quiet⟩ := h.quiet
  have eq (i) (hi : i ≤ a.getD n) : (c i).stop = none ∧ (c i).paid = i ∧ run step i x = c i := by
    induction i with
    | zero => rw [init]; exact ⟨rfl,rfl,rfl⟩
    | succ i ih =>
      obtain ⟨go,paid,runEq⟩ := ih (by omega)
      obtain ⟨next,e⟩ := more i (quiet i hi)
      refine ⟨next,?_,by rw [restart_at_paid_cut,runEq,e]⟩
      rw [e,continuation,go,run] at next ⊢
      cases t : step (c i).state <;> simp [t,Cut.before,Cut.empty,run,paid] at next ⊢
  obtain ⟨go,paid,runEq⟩ := eq _ (Nat.le_refl _)
  exact ⟨by omega,go,by rw [paid,runEq]⟩

/-! ### 出力のない周期
比較点からの課金数と完了数だけを記憶する。状態が戻れば同じ区間を何周でも合成できる。
通常の一歩だけなら比較点は 0, 1, 3, 7, … と移動する。出力したら記録を取り直す。
-/
private structure Mark (S : Type u) where
  start : S
  paid : Nat := 0
  done : Nat := 0
private def Seen (step : S → Tick S E R) (m : Mark S) (x : S) :=
  run step m.paid m.start = ⟨x,none,m.paid,m.done,[]⟩
private def selectCut [DecidableEq S] (take : Nat → S → Cut S E R) (m : Mark S) (b : Nat) (x : S) :=
  if 0 < m.paid ∧ x = m.start then
    let laps := b / m.paid
    ⟨x,none,laps*m.paid,laps*m.done,[]⟩
  else take b x
private theorem select_ok [DecidableEq S] {step : S → Tick S E R} {take : Nat → S → Cut S E R}
    (ok : ∀ n s, Prefix step n s (take n s)) {m : Mark S} {x : S} (h : Seen step m x) (b : Nat) :
    Prefix step b x (selectCut take m b x) := by
  rw [selectCut];split
  · next e =>
    obtain ⟨_,rfl⟩ := e
    refine ⟨Nat.div_mul_le_self ..,rfl,?_⟩
    suffices ∀ k, run step (k*m.paid) m.start = ⟨m.start,none,k*m.paid,k*m.done,[]⟩ from this _
    intro k; induction k with
    | zero => simp [run,Cut.empty]
    | succ k ih =>
      unfold Seen at h
      simp only [Nat.succ_mul,restart_at_paid_cut,ih,continuation,h,Cut.before,List.nil_append]
  · exact ok b x

private def update (m : Mark S) (i : Nat) (c : Cut S E R) (y : S) (r : Bool) (es : List E) : Mark S :=
  if 2*m.paid < i ∧ c.effects.isEmpty ∧ es.isEmpty then
    ⟨m.start,m.paid+c.paid+1,m.done+c.retired+r.toNat⟩
  else {start := y}
private theorem update_ok {step : S → Tick S E R} {m : Mark S} {x y : S} {c : Cut S E R}
    {b r es} (h : Seen step m x) (p : Prefix step b x c) (e : step c.state = .next y r es) (i : Nat) :
    Seen step (update m i c y r es) y := by
  rw [update]; split
  · next good =>
    have a := List.isEmpty_iff.mp good.2.1
    have u := List.isEmpty_iff.mp good.2.2
    unfold Seen at *
    simp only [restart_at_paid_cut,h,continuation,p.2.2,p.2.1,Cut.before,a,List.nil_append]
    simp only [run,e,u,Cut.before,Cut.empty,
      List.nil_append,Nat.add_zero]
  · rfl
private def interpret [DecidableEq S] (step : S → Tick S E R) (take : Nat → S → Cut S E R)
    (n : Nat) (x : S) (paid done : Nat) (rev : List E) (m : Mark S) : Cut S E R :=
  match n with
  | 0 => ⟨x,none,paid,done,rev.reverse⟩
  | b+1 =>
    let c := selectCut take m b x
    let i := paid+c.paid
    let j := done+c.retired
    let log := c.effects.reverseAux rev
    match step c.state with
    | .next y r es =>
      interpret step take (b-c.paid) y (i+1) (j+r.toNat) (es.reverseAux log) (update m paid c y r es)
    | .stopped y why p r es => ⟨y,some why,i+p.toNat,j+r.toNat,log.reverseAux es⟩
termination_by n
decreasing_by omega

/-- take は予算内の停止しない先頭区間を返す。Prefix が一歩ずつの実行との接点。 -/
def executeWith [DecidableEq S] (step : S → Tick S E R) (B : Nat) (x : S)
    (take : Nat → S → Cut S E R) := interpret step take B x 0 0 [] {start := x}
theorem executeWith_eq [DecidableEq S] (step : S → Tick S E R) (B : Nat) (x : S)
    (take : Nat → S → Cut S E R) (ok : ∀ n s, Prefix step n s (take n s)) :
    executeWith step B x take = run step B x := by
  suffices ∀ n a i j es m, Seen step m a → interpret step take n a i j es m =
      (run step n a).before es.reverse i j by
    simpa [executeWith,Cut.before] using this B x 0 0 [] {start := x} rfl
  intro n
  induction n using Nat.strongRecOn with
  | ind n ih =>
    intro a i j es m seen
    cases n with
    | zero => simp [interpret,run,Cut.empty,Cut.before]
    | succ b =>
      let c := selectCut take m b a
      have cert : Prefix step b a c := select_ok ok seen b
      have ⟨le,go,eq⟩ := cert
      have dec : b+1 = c.paid + ((b-c.paid)+1) := by omega
      conv => rhs; rw [dec,restart_at_paid_cut,eq]
      rw [interpret]
      simp only [continuation,go,run]
      cases e : step c.state with
      | stopped => simp [show selectCut take m b a = c from rfl,Cut.before,List.reverseAux_eq,
                         Nat.add_assoc,List.append_assoc]
      | next y r out =>
        have valid := update_ok seen cert e i
        simp [show selectCut take m b a = c from rfl,
          ih (b-c.paid) (by omega) _ _ _ _ _ valid,Cut.before,List.reverseAux_eq,Nat.add_assoc,List.append_assoc]

/-- 状態に等値判定があれば、通常の一歩の関数にも周期検出を適用できる。 -/
def exec [DecidableEq S] (step : S → Tick S E R) (B : Nat) (x : S) :=
  executeWith step B x (fun _ s => .empty s)
theorem exec_eq [DecidableEq S] (step : S → Tick S E R) (B : Nat) (x : S) :
    exec step B x = run step B x := executeWith_eq _ _ _ _ (Prefix.empty step)
end Dyadic

-- Projection
namespace Dyadic
/-! ### 状態の写像 -/
def Tick.map (f : S → P) : Tick S E Reason → Tick P E Reason
  | .next s r e => .next (f s) r e
  | .stopped s w c r e => .stopped (f s) w c r e
def Cut.map (f : S → P) (cut : Cut S E Reason) : Cut P E Reason :=
  ⟨f cut.state, cut.stop, cut.paid, cut.retired, cut.effects⟩
def Stable (step : S → Tick S E Reason) (project : S → P) : Prop :=
  ∀ s t, project s = project t → (step s).map project = (step t).map project
theorem backward_fiber_condition (step : S → Tick S E Reason) (project : S → P)
    (represent : P → S) (onFiber : ∀ p, project (represent p) = p) :
    Stable step project ↔
      ∃ interp : P → Tick P E Reason, ∀ s, interp (project s) = (step s).map project := by
  constructor
  · intro stable
    exact ⟨fun p => (step (represent p)).map project,
      fun s => stable (represent (project s)) s (onFiber (project s))⟩
  · intro existsInterp s t same
    obtain ⟨interp, law⟩ := existsInterp
    rw [← law s, ← law t, same]

theorem all_cuts_refine {step : S → Tick S E Reason} {project : S → P}
    {interp : P → Tick P E Reason}
    (law : ∀ s, interp (project s) = (step s).map project) (paid : Nat) (s : S) :
    run interp paid (project s) = (run step paid s).map project := by
  induction paid generalizing s with
  | zero => rfl
  | succ paid ih =>
    simp only [run, law s]
    cases step s with
    | next t retired trace =>
      simp only [Tick.map, ih]
      rfl
    | stopped t why charged retired trace => rfl

/-! ## 保存する状態の最小性
すべての有限長の観測とステップ情報が一致する状態を同一視する。
この商は仕様にだけ使う。実行時に全列を保持する必要はない。
-/

namespace Projection
def saved : Tick S E Reason → S
  | .next s _ _ => s
  | .stopped s _ _ _ _ => s
def label (t : Tick S E Reason) : Tick Unit E Reason := t.map (fun _ => ())
theorem tick_eq {project : S → P} {x y : Tick S E Reason}
    (hl : label x = label y) (hs : project (saved x) = project (saved y)) :
    x.map project = y.map project := by cases x <;> cases y <;> simp_all [label, saved, Tick.map]
theorem label_of_map {project : S → P} {x y : Tick S E Reason}
    (h : x.map project = y.map project) : label x = label y := by
  have e := congrArg label h
  cases x <;> cases y <;> simp_all [label, Tick.map]
theorem saved_of_map {project : S → P} {x y : Tick S E Reason}
    (h : x.map project = y.map project) : project (saved x) = project (saved y) := by
  have e := congrArg saved h
  cases x <;> cases y <;> simp_all [saved, Tick.map]
def viewAt (step : S → Tick S E Reason) (observe : S → A) : Nat → S → List (A × Option (Tick Unit E Reason))
  | 0, s => [(observe s, none)]
  | n+1, s => (observe s, some (label (step s))) :: viewAt step observe n (saved (step s))
def Same (step : S → Tick S E Reason) (observe : S → A) (s t : S) : Prop :=
  ∀ n, viewAt step observe n s = viewAt step observe n t
def viewSetoid (step : S → Tick S E Reason) (observe : S → A) : Setoid S where
  r := Same step observe
  iseqv := ⟨fun _ _ => rfl, fun h n => (h n).symm, fun h k n => (h n).trans (k n)⟩
def key (step : S → Tick S E Reason) (observe : S → A) (s : S) : Quotient (viewSetoid step observe) :=
  Quotient.mk _ s
theorem same_iff_key {step : S → Tick S E Reason} {observe : S → A} {s t : S} :
    Same step observe s t ↔ key step observe s = key step observe t := by
  unfold key
  exact ⟨fun h => Quotient.sound h,fun h => Quotient.exact h⟩
theorem same_unfold {step : S → Tick S E Reason} {observe : S → A} {s t : S}
    (h : Same step observe s t) :
    observe s = observe t ∧ label (step s) = label (step t) ∧
      Same step observe (saved (step s)) (saved (step t)) := by
  have e := h 1
  simp only [viewAt, List.cons.injEq, Prod.mk.injEq, Option.some.injEq] at e
  exact ⟨e.1.1,e.1.2,fun n => (List.cons.inj (h (n+1))).2⟩
theorem key_stable (step : S → Tick S E Reason) (observe : S → A) :
    Stable step (key step observe) := by
  intro s t e
  obtain ⟨_, tags, next⟩ := same_unfold (same_iff_key.mpr e)
  exact tick_eq tags (same_iff_key.mp next)
theorem key_preserves_view {step : S → Tick S E Reason} {observe : S → A} {s t : S}
    (e : key step observe s = key step observe t) : observe s = observe t :=
  (same_unfold (same_iff_key.mpr e)).1
theorem no_coarser_stable_key {step : S → Tick S E Reason} {observe : S → A}
    {project : S → P} (stable : Stable step project)
    (visible : ∀ s t, project s = project t → observe s = observe t)
    {s t : S} (e : project s = project t) : key step observe s = key step observe t := by
  apply same_iff_key.mp
  intro n
  induction n generalizing s t with
  | zero => simp [viewAt, visible s t e]
  | succ n ih =>
    have h := stable s t e
    simp only [viewAt, visible s t e, label_of_map h, ih (saved_of_map h)]

theorem finite_distinction {step : S → Tick S E Reason} {observe : S → A} {s t : S}
    (ne : key step observe s ≠ key step observe t) :
    ∃ n, viewAt step observe n s ≠ viewAt step observe n t :=
  Classical.not_forall.mp (mt same_iff_key.mp ne)
theorem rejected_merge {step : S → Tick S E Reason} {observe : S → A}
    {project : S → P} {s t : S} (e : project s = project t)
    (different : key step observe s ≠ key step observe t) :
    (∃ n, viewAt step observe n s ≠ viewAt step observe n t) ∧
    ¬ (Stable step project ∧ ∀ x y, project x = project y → observe x = observe y) := by
  exact ⟨finite_distinction different, fun h => different (no_coarser_stable_key h.1 h.2 e)⟩
def quotientTick (step : S → Tick S E Reason) (observe : S → A) :
    Quotient (viewSetoid step observe) → Tick (Quotient (viewSetoid step observe)) E Reason :=
  Quotient.lift (fun s => (step s).map (key step observe))
    (fun x y same => key_stable step observe x y (same_iff_key.mp same))
theorem quotient_all_cuts (step : S → Tick S E Reason) (observe : S → A) (fuel : Nat) (s : S) :
    run (quotientTick step observe) fuel (key step observe s) =
      (run step fuel s).map (key step observe) :=
  all_cuts_refine (step := step) (project := key step observe)
    (interp := quotientTick step observe) (fun _ => rfl) fuel s
end Projection
end Dyadic

-- Valuation
namespace Dyadic
/-- 幅 w の法。 -/
abbrev W (w : Nat) : Int := 2 ^ w
theorem weaken {k n : Nat} {x : Int} (h : k ≤ n) (d : W n ∣ x) : W k ∣ x := by
  obtain ⟨m, rfl⟩ := Nat.le.dest h
  exact Int.dvd_trans ⟨W m, Int.pow_add 2 k m⟩ d
theorem shadow {d x y : Int} (e : d ∣ x - y) : d ∣ x ↔ d ∣ y := by
  constructor
  · intro h
    simpa only [show x - (x - y) = y by omega] using Int.dvd_sub h e
  · intro h
    simpa using Int.dvd_add e h
theorem factor_shift (k a : Nat) (x : Int) : W k ∣ W a * x ↔ W (k-a) ∣ x := by
  by_cases h : a ≤ k
  · have e : W k = W a * W (k-a) := by rw [W, W, W, ← Int.pow_add, Nat.add_sub_of_le h]
    rw [e, Int.mul_dvd_mul_iff_left (Int.ne_of_gt (Int.pow_pos (by decide)))]
  · rw [show k-a = 0 by omega]
    exact iff_of_true (weaken (by omega) (Int.dvd_mul_right ..)) (by simp [W])

theorem odd_cancel {u : Int} (ho : u % 2 = 1) (w : Nat) (z : Int) : W w ∣ u*z ↔ W w ∣ z := by
  induction w generalizing z with
  | zero => simp [W]
  | succ w ih =>
    refine ⟨fun h => ?_, fun h => Int.dvd_mul_of_dvd_right h⟩
    have even : (2 : Int) ∣ u*z := weaken (k := 1) (by omega) h
    rw [Int.dvd_iff_emod_eq_zero, Int.mul_emod, ho] at even
    have hz : z = 2 * (z / 2) := by omega
    rw [show W (w+1) = 2 * W w by simp [W, Int.pow_succ, Int.mul_comm],
      hz, Int.mul_left_comm u, Int.mul_dvd_mul_iff_left (by decide : (2 : Int) ≠ 0)] at h
    rw [show W (w+1) = 2 * W w by simp [W, Int.pow_succ, Int.mul_comm], hz]
    exact Int.mul_dvd_mul (Int.dvd_refl 2) ((ih _).mp h)

theorem pow_ne (n : Nat) : W n ≠ 0 := Int.ne_of_gt (Int.pow_pos (by decide))
theorem tz_iff {x : Int} (nz : x ≠ 0) (k : Nat) : k ≤ x.trailingZeros ↔ W k ∣ x := by
  refine ⟨fun e => weaken e (Int.two_pow_trailingZeros_dvd nz), fun d => ?_⟩
  by_cases h : k ≤ x.trailingZeros
  · exact h
  · exact (Int.two_pow_trailingZeros_add_one_not_dvd nz (weaken (by omega) d)).elim
def valuation (n : Nat) (x : Int) := if x = 0 then n else min n x.trailingZeros
theorem valuation_iff (n k : Nat) (x : Int) : k ≤ valuation n x ↔ k ≤ n ∧ W k ∣ x := by
  by_cases z : x = 0
  · simp [z, valuation]
  · simp [valuation, z, Nat.le_min, tz_iff z]
theorem mod_preserves {k n : Nat} (le : k ≤ n) (x : Int) : W k ∣ x % W n ↔ W k ∣ x := by
  apply shadow
  apply weaken le
  exact ⟨-(x/W n), by rw [Int.mul_neg]; have := Int.emod_add_mul_ediv x (W n); omega⟩
end Dyadic

-- Polynomial
namespace Dyadic
/-! ## 多項式の共通操作 -/
abbrev Poly := List Int
def eval : Poly → Int → Int
  | [], _ => 0
  | c :: p, x => c + x * eval p x

/-- c + (a + bX)P。変数変換と Newton 基底の変換で共有する。 -/
def push (a b : Int) : Int → Poly → Poly
  | c, [] => [c]
  | c, u :: p => (c + a*u) :: push a b (b*u) p
theorem eval_push (a b c x : Int) (p : Poly) :
    eval (push a b c p) x = c + (a + b*x) * eval p x := by
  induction p generalizing c with
  | nil => simp [push, eval]
  | cons u p ih => rw [push, eval, ih, eval]; grind
def affine (a b : Int) : Poly → Poly
  | [] => []
  | c :: p => push a b c (affine a b p)
theorem eval_affine (p : Poly) (a b x : Int) : eval (affine a b p) x = eval p (a + b*x) := by
  induction p with
  | nil => rfl
  | cons c p ih => rw [affine, eval_push, ih, eval]
theorem length_push (p : Poly) (a b c : Int) : (push a b c p).length = p.length + 1 := by
  induction p generalizing c <;> simp_all [push]
theorem length_affine (p : Poly) (a b : Int) : (affine a b p).length = p.length := by
  induction p <;> simp_all [affine, length_push]
def reduce (n : Nat) (p : Poly) : Poly := p.map (· % W n)
theorem reduce_ok (p : Poly) (m x : Int) : m ∣ eval p x - eval (p.map (· % m)) x := by
  induction p with
  | nil => simp [eval]
  | cons a p ih =>
    obtain ⟨q,hq⟩ := ih
    have := Int.emod_add_mul_ediv a m
    refine ⟨x*q+a/m,?_⟩
    rw [List.map_cons,eval,eval]
    grind

theorem eval_reduce (n : Nat) (p : Poly) (x : Int) : W n ∣ eval (reduce n p) x - eval p x := by
  rw [← Int.neg_sub]
  exact Int.dvd_neg.mpr (reduce_ok p (W n) x)

-- 変数を 2X または 1+2X に置き換えると定数項以外はすべて偶数になる。
def EvenCoeffs (p : Poly) : Prop := ∀ c ∈ p, (2 : Int) ∣ c
instance (p : Poly) : Decidable (EvenCoeffs p) := by
  unfold EvenCoeffs
  infer_instance
private theorem tail_push {p : Poly} (h : EvenCoeffs p.tail) (a c : Int) :
    EvenCoeffs (push a 2 c p).tail := by
  induction p generalizing c with
  | nil => simp [push, EvenCoeffs]
  | cons u p ih =>
    change EvenCoeffs p at h
    change EvenCoeffs (push a 2 (2*u) p)
    cases p with
    | nil => simp [push, EvenCoeffs]
    | cons v p =>
      have ev := h v (by simp)
      have rest := ih (fun z hz => h z (by simp_all)) (2*u)
      rw [push]
      exact List.forall_mem_cons.mpr
        ⟨Int.dvd_add (Int.dvd_mul_right _ _) (Int.dvd_mul_of_dvd_right ev), rest⟩

theorem tail_affine (a : Int) (p : Poly) : EvenCoeffs (affine a 2 p).tail := by
  induction p with
  | nil => simp [affine, EvenCoeffs]
  | cons c p ih => exact tail_push ih a c
def divide (s : Nat) (p : Poly) : Poly := p.map (· / W s)
theorem eval_divide {s : Nat} {p : Poly} (h : ∀ c ∈ p, W s ∣ c) (x : Int) :
    eval p x = W s * eval (divide s p) x := by
  induction p with
  | nil => simp [divide, eval]
  | cons a p ih =>
    obtain ⟨ha, hp⟩ := List.forall_mem_cons.mp h
    change a + x * eval p x = W s * (a / W s + x * eval (divide s p) x)
    rw [ih hp, Int.mul_add, Int.mul_ediv_cancel' ha]
    grind
theorem eval_half (p : Poly) (x : Int) (h : EvenCoeffs p) :
    eval p x = 2 * eval (p.map (· / 2)) x := by exact eval_divide (s:=1) h x
theorem eval_parity (p : Poly) (x : Int) (h : EvenCoeffs p.tail) :
    (2 : Int) ∣ eval p x ↔ (2 : Int) ∣ p.headD 0 := by
  cases p with
  | nil => rfl
  | cons c p =>
    rw [eval, eval_half p x h]
    simp only [List.headD_cons]
    exact shadow ⟨x * eval (p.map (· / 2)) x, by grind⟩

/-! ### 共通因子を一度に取り出す -/
def content (n : Nat) : Poly → Nat
  | [] => n
  | a :: p => min (valuation n a) (content n p)
theorem content_iff (n k : Nat) (p : Poly) : k ≤ content n p ↔ k ≤ n ∧ ∀ c ∈ p, W k ∣ c := by
  induction p with
  | nil => simp [content]
  | cons a p ih =>
    simp only [content, Nat.le_min, valuation_iff, ih, List.forall_mem_cons]
    grind

/-- 係数の高次側に並ぶ零を消す。 -/
def trim : Poly → Poly
  | [] => []
  | a :: p =>
    let q := trim p
    if a = 0 ∧ q = [] then [] else a :: q
theorem eval_trim (p : Poly) (x : Int) : eval (trim p) x = eval p x := by
  induction p with
  | nil => rfl
  | cons a p ih =>
    rw [trim, eval, ← ih]
    dsimp only
    split
    · next h => rw [h.1, h.2]; simp [eval]
    · rfl

/-- 奇数係数の最高次数に 1 を足した値。全係数が偶数なら 0。 -/
def topOdd : Poly → Nat
  | [] => 0
  | a :: p =>
    let i := topOdd p
    if i > 0 then i+1 else if a%2 = 1 then 1 else 0

/-! ### 根を合同類で返す
同じ木に対し、開始位置だけ変えて検索するときは classes の結果を再利用できる。
-/
structure Coset where
  base : Int
  bits : Nat
  deriving Repr, DecidableEq

namespace Coset
def Contains (c : Coset) (x : Int) := W c.bits ∣ x - c.base
def delay (c : Coset) (start : Int) := ((c.base - start) % W c.bits).toNat
theorem delay_first (c : Coset) (start : Int) :
    First (fun i => c.Contains (start+i)) (some (c.delay start)) := by
  let m := W c.bits
  have pos : 0 < m := Int.pow_pos (by decide)
  have nn := Int.emod_nonneg (c.base-start) (Int.ne_of_gt pos)
  have lt := Int.emod_lt_of_pos (c.base-start) pos
  have decomp := Int.emod_add_mul_ediv (c.base-start) m
  have hit : c.Contains (start+c.delay start) := by
    refine ⟨-((c.base-start) / m), ?_⟩
    change start + ↑((c.base-start) % m).toNat - c.base = m * _
    rw [Int.mul_neg]
    omega
  constructor
  · rintro i e; cases e; exact hit
  · intro i hi
    refine ⟨_, rfl, ?_⟩
    have d : m ∣ (c.delay start : Int) - i := by
      obtain ⟨q, h⟩ := Int.dvd_sub hit hi
      exact ⟨q, by unfold m; omega⟩
    have small : (c.delay start : Int) < m := by unfold delay; exact Int.toNat_of_nonneg nn ▸ lt
    by_cases h : c.delay start ≤ i
    · exact h
    · have := Int.le_of_dvd (by omega) d
      omega
end Coset

def nextRoot (cs : List Coset) (start : Int) : Option Nat :=
  select (fun c => some (c.delay start)) cs
end Dyadic

-- Hensel
namespace Dyadic
/-! ## 単根の精度倍増
法 2 で与えた根の導関数が奇数なら、この偶奇のすべての根は一つの合同類になる。
二分木を作らずに代表元を得る。更新ごとに根と逆元の両方を剰余に戻す。
-/

namespace Factor
/-- 実行時に各段で使う精度。最後の段だけ上限で切る。 -/
def schedule (k n : Nat) : List Nat :=
  if 1 ≤ k ∧ k < n then
    if 2*k < n then 2*k :: schedule (2*k) n else [n]
  else []
termination_by n-k
decreasing_by omega

theorem schedule_bound (k n : Nat) (ok : 1 ≤ k ∧ k < n) :
    let xs := schedule k n
    xs.sum + 2*k < 3*n ∧ k*2^(xs.length-1) < n := by
  rw [schedule,ite_eq_left ok]
  split
  · next h =>
    have e := schedule_bound (2*k) n ⟨by omega,h⟩
    have pos : (schedule (2*k) n).length > 0 := by
      rw [schedule,ite_eq_left (by omega)]; split <;> simp
    simp only [List.sum_cons,List.length_cons,Nat.add_sub_cancel]
    refine ⟨by omega,?_⟩
    have a := e.2
    rw [Nat.mul_assoc,Nat.mul_left_comm 2 k,← Nat.pow_succ', Nat.succ_eq_add_one,Nat.sub_add_cancel pos] at a
    exact a
  · simp; omega
termination_by n-k
decreasing_by omega

theorem rounds_le (n : Nat) : (schedule 1 n).length ≤ (n-1).log2+1 := by
  by_cases h : 1<n
  · have e := (schedule_bound 1 n ⟨Nat.le_refl _,h⟩).2
    rw [Nat.one_mul] at e
    have := (Nat.le_log2 (show n-1 ≠ 0 by omega)).mpr (Nat.le_sub_one_of_lt e)
    omega
  · rw [schedule,ite_eq_right (by omega)]; simp
end Factor

namespace Hensel

-- 値と導関数を一度の Horner 評価で得る。
private def jet : Poly → Int → Int × Int
  | [], _ => (0, 0)
  | c :: p, x =>
    let z := jet p x
    (c + x*z.1, z.1 + x*z.2)
def slope (p : Poly) (x : Int) := (jet p x).2
theorem slope_cons (c : Int) (p : Poly) (x : Int) :
    slope (c :: p) x = eval p x + x * slope p x := by
  have h : (jet p x).1 = eval p x := by induction p <;> simp_all [jet, eval]
  simp only [slope, jet, h]
theorem taylor (p : Poly) (x h : Int) :
    (∃ q, eval p (x+h) = eval p x + slope p x*h + h*h*q) ∧
    (∃ r, slope p (x+h) = slope p x + h*r) := by
  induction p with
  | nil => exact ⟨⟨0, by simp [eval, slope, jet]⟩, ⟨0, by simp [slope, jet]⟩⟩
  | cons c p ih =>
    obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := ih
    exact ⟨⟨slope p x + (x+h)*q, by simp only [eval, slope_cons, hq]; grind⟩,
           ⟨2*slope p x + h*q + (x+h)*r, by simp only [slope_cons, hq, hr]; grind⟩⟩

structure Good (p : Poly) (d x v : Int) : Prop where
  root : d ∣ eval p x
  inv : d ∣ 1 - slope p x * v
private theorem trim {p : Poly} {d x v : Int} (ok : Good p d x v) : Good p d (x % d) (v % d) := by
  let h := -(d * (x / d))
  have ex : x % d = x+h := by have := Int.emod_add_mul_ediv x d; unfold h; omega
  have ev : v % d = v-d*(v/d) := by have := Int.emod_add_mul_ediv v d; omega
  obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := taylor p x h
  constructor
  · rw [ex, hq]
    refine Int.dvd_add (Int.dvd_add ok.root ?_) ?_
    · exact ⟨-(x/d)*slope p x, by unfold h; grind⟩
    · exact ⟨-(x/d)*h*q, by unfold h; grind⟩
  · apply (shadow (y := 1 - slope p x*v) ?_).mpr ok.inv
    refine ⟨(x/d)*r*v + slope p (x%d)*(v/d), ?_⟩
    rw [ev, ex, hr]
    unfold h
    grind

-- Horner の各段で値と導関数を法 m に戻す。
private def jetMod (m x : Int) : Poly → Int × Int
  | [] => (0,0)
  | c :: p =>
    let z := jetMod m x p
    ((c%m + x*z.1) % m, (z.1 + x*z.2) % m)
theorem mul_mod (a b m : Int) : a%m * b % m = a*b % m := by
  rw [Int.mul_emod, Int.emod_emod, ← Int.mul_emod]
private theorem mul_mod' (a b m : Int) : a * (b%m) % m = a*b % m := by
  rw [Int.mul_comm, mul_mod, Int.mul_comm]
private theorem jet_mod (p : Poly) (m x : Int) :
    jetMod m (x%m) p = (eval p x % m, slope p x % m) := by
  have horner (c y : Int) : (c + x%m * (y%m)) % m = (c+x*y)%m := by
    rw [← Int.add_emod_emod c, mul_mod, mul_mod', Int.add_emod_emod]
  induction p with
  | nil => simp [jetMod, eval, slope, jet]
  | cons c p ih => simp only [jetMod, ih, eval, slope_cons, Int.emod_add_emod, horner]
private def atMod (p : Poly) (m x v : Int) : Int × Int :=
  let y := (x - (jetMod m (x%m) p).1 * v % m) % m
  let z := (jetMod m y p).2
  (y, v * ((2 - z*v % m) % m) % m)
private theorem atMod_eq (p : Poly) (d x v : Int) :
    atMod p d x v =
      let y := x + -(eval p x * v)
      (y % d, (v * (2 - slope p y * v)) % d) := by
  simp only [atMod, jet_mod, mul_mod, mul_mod', Int.sub_emod_emod]
  rfl
private theorem refine_ok {p : Poly} {d m x v : Int} (ok : Good p d x v)
    (lo : d ∣ m) (hi : m ∣ d*d) :
    Good p m (atMod p m x v).1 (atMod p m x v).2 ∧ d ∣ (atMod p m x v).1 - x := by
  rw [atMod_eq]
  let h := -(eval p x * v)
  let y := x+h
  have hd : d ∣ h := Int.dvd_neg.mpr (Int.dvd_mul_of_dvd_left ok.root)
  obtain ⟨⟨q, hq⟩, ⟨r, hr⟩⟩ := taylor p x h
  have inv : d ∣ 1 - slope p y * v := by
    rw [show slope p y = slope p x + h*r from hr,
        show 1 - (slope p x+h*r)*v = 1 - slope p x*v - h*(r*v) by grind]
    exact Int.dvd_sub ok.inv (Int.dvd_mul_of_dvd_left hd)
  constructor
  · apply trim
    constructor
    · have main := Int.mul_dvd_mul ok.root ok.inv
      have rest : d*d ∣ h*h*q := Int.dvd_mul_of_dvd_left (Int.mul_dvd_mul hd hd)
      change m ∣ eval p (x+h)
      rw [hq, show eval p x + slope p x*h = eval p x*(1-slope p x*v) by unfold h; grind]
      exact Int.dvd_trans hi (Int.dvd_add main rest)
    · change m ∣ 1 - slope p y * (v * (2 - slope p y * v))
      rw [show 1 - slope p y * (v * (2 - slope p y * v)) =
          (1-slope p y*v)*(1-slope p y*v) by grind]
      exact Int.dvd_trans hi (Int.mul_dvd_mul inv inv)
  · change d ∣ y % m - x
    have h := Int.emod_add_mul_ediv y m
    rw [show y%m-x = -(eval p x*v) - m*(y/m) by unfold y at *; omega]
    exact Int.dvd_sub hd (Int.dvd_mul_of_dvd_left lo)

def step (p : Poly) (d x v : Int) := atMod p (d*d) x v
theorem double {p : Poly} {d x v : Int} (ok : Good p d x v) :
    Good p (d*d) (step p d x v).1 (step p d x v).2 ∧ d ∣ (step p d x v).1 - x :=
  refine_ok ok (Int.dvd_mul_right ..) (Int.dvd_refl _)
private def runLift (p : Poly) (k n : Nat) (x v : Int) :=
  (Factor.schedule k n).foldl (fun z t => atMod p (W t) z.1 z.2) (x,v)
def lift (p : Poly) (a : Int) (rounds : Nat) := runLift p 1 (2^rounds) a 1
private theorem even_trans {x y z : Int} (a : W 1 ∣ x-y) (b : (2 : Int) ∣ y-z) :
    (2 : Int) ∣ x-z := by
  change (2 : Int) ∣ x-y at a
  omega
private theorem lift_ok {p : Poly} {k n : Nat} {x v : Int}
    (seed : Good p (W k) x v) (pos : 1 ≤ k) (le : k ≤ n) :
    let z := runLift p k n x v
    Good p (W n) z.1 z.2 ∧ (2 : Int) ∣ z.1 - x := by
  unfold runLift
  rw [Factor.schedule]
  split
  · have next (t : Nat) (lo : k ≤ t) (hi : t ≤ 2*k) :=
      refine_ok seed (weaken lo (Int.dvd_refl _))
        (weaken hi (by rw [Nat.two_mul,W,Int.pow_add]; exact Int.dvd_refl _))
    split
    · next h =>
      obtain ⟨good,near⟩ := next (2*k) (by omega) (Nat.le_refl _)
      obtain ⟨a,b⟩ := lift_ok good (by omega) (Nat.le_of_lt h)
      exact ⟨a,even_trans b (weaken pos near)⟩
    · obtain ⟨a,b⟩ := next n le (by omega)
      exact ⟨a,weaken pos b⟩
  · have := show k=n by omega
    subst n; exact ⟨seed,by simp⟩
termination_by n-k
decreasing_by omega

def root (p : Poly) (a : Int) (w : Nat) : Coset := ⟨(runLift p 1 w a 1).1 % W w,w⟩
theorem root_iff {p : Poly} {a : Int} (seed : Good p 2 a 1) {w : Nat} (pos : 0 < w)
    (x : Int) : (root p a w).Contains x ↔ (2 : Int) ∣ x-a ∧ W w ∣ eval p x := by
  let z := runLift p 1 w a 1
  obtain ⟨ok,near⟩ := lift_ok (k:=1) seed (Nat.le_refl _) pos
  have good : Good p (W w) (z.1 % W w) (z.2 % W w) := trim ok
  let b := z.1 % W w
  have same : (2 : Int) ∣ b-a := by
    have h : W w ∣ z.1 - b := ⟨z.1 / W w, by
      have := Int.emod_add_mul_ediv z.1 (W w); unfold b; omega⟩
    change (2 : Int) ∣ z.1 - a at near
    have e := Int.dvd_sub near (weaken (k := 1) pos h)
    rwa [show z.1 - a - (z.1 - b) = b-a by omega] at e
  let t := x-b
  obtain ⟨q, hq⟩ := (taylor p b t).1
  have link : W w ∣ eval p x ↔ W w ∣ (slope p b + t*q)*t := by
    apply shadow
    rw [show b+t = x by unfold t; omega] at hq
    rw [hq, show eval p b + slope p b*t + t*t*q - (slope p b + t*q)*t = eval p b by grind]
    exact good.root
  change W w ∣ x-b ↔ _
  rw [link]
  constructor
  · intro h
    exact ⟨even_trans (weaken (k := 1) pos h) same,
           Int.dvd_mul_of_dvd_right h⟩
  · rintro ⟨h, u⟩
    have odd : (slope p b + t*q) % 2 = 1 := by
      have inv : (2 : Int) ∣ 1 - slope p b * (z.2 % W w) := weaken (k := 1) pos good.inv
      have st : slope p b % 2 = 1 := by
        by_cases e : slope p b % 2 = 0
        · have d : (2 : Int) ∣ slope p b * (z.2 % W w) :=
            Int.dvd_mul_of_dvd_left (Int.dvd_iff_emod_eq_zero.mpr e)
          omega
        · omega
      have d : (2 : Int) ∣ t*q := Int.dvd_mul_of_dvd_left (by unfold t; omega)
      omega
    exact (odd_cancel odd w t).mp u
end Hensel
end Dyadic

-- Monic
namespace Dyadic
/-! ## モニック除算と下降階乗基底
除数 Q の最高係数 1 は格納しない。一つの Horner 段で余りを更新し、
取り出した一桁をもう一度同じ段に通すと、Q² による余りも得られる。
-/
structure Monic where
  lower : Poly
  deriving Repr, DecidableEq

namespace Monic
def degree (q : Monic) := q.lower.length
def coefficients (q : Monic) := q.lower ++ [1]
def parse (p : Poly) : Option Monic :=
  if p.getLast? = some 1 then some ⟨p.dropLast⟩ else none
theorem parse_iff (p : Poly) (q : Monic) : parse p = some q ↔ p = q.coefficients := by
  by_cases zero : p = []
  · simp [zero, parse, coefficients]
  · conv => lhs; rw [← List.dropLast_concat_getLast zero]
    conv => rhs; rw [← List.dropLast_concat_getLast zero]
    cases q
    simp [parse, coefficients]
    grind
private theorem snoc (p : Poly) (a x : Int) : eval (p ++ [a]) x = eval p x + x^p.length * a := by
  induction p with
  | nil => simp [eval]
  | cons b p ih =>
    rw [List.cons_append, eval, eval, ih, List.length_cons, Int.pow_succ]
    grind
private def cancel (c m : Int) : Poly → Poly → Poly
  | x::p, y::q => (x-c*y)%m :: cancel c m p q
  | _, _ => []
private theorem cancel_ok (c m x : Int) (p q : Poly) (h : p.length = q.length) :
    (cancel c m p q).length = q.length ∧
    m ∣ eval p x - c*eval q x - eval (cancel c m p q) x := by
  induction p generalizing q with
  | nil => cases q <;> simp_all [eval,cancel]
  | cons a p ih =>
    cases q with
    | nil => simp at h
    | cons b q =>
      obtain ⟨len,t,ht⟩ := ih q (by simpa using h)
      have := Int.emod_add_mul_ediv (a-c*b) m
      refine ⟨by simp [cancel,len], x*t+(a-c*b)/m, ?_⟩
      simp only [eval,cancel]
      grind

/-- m = 0 は無制限の整数演算。m = W w なら更新ごとに w ビットに戻す。 -/
def step (q : Monic) (m root a : Int) (r : Poly) : Int × Poly :=
  let p := push (-root) 1 a r
  if r.length < q.degree then (0, p.map (· % m)) else
  let c := p.getLast?.getD 0
  (c, cancel c m p.dropLast q.lower)
theorem step_ok (q : Monic) (m root a x : Int) (r : Poly) (fit : r.length ≤ q.degree) :
    let z := q.step m root a r
    z.2.length = min q.degree (r.length+1) ∧
    m ∣ a + (x-root)*eval r x - (eval q.coefficients x * z.1 + eval z.2 x) := by
  let p := push (-root) 1 a r
  have len : p.length = r.length+1 := length_push ..
  have val : eval p x = a+(x-root)*eval r x := by unfold p; rw [eval_push]; grind
  unfold step
  dsimp only
  split
  · next lt =>
    refine ⟨by simp [length_push, Nat.min_eq_right lt], ?_⟩
    simpa [val] using reduce_ok p m x
  · next full =>
    have sz : p.dropLast.length = q.lower.length := by
      rw [List.length_dropLast, len, Nat.add_sub_cancel]
      exact Nat.le_antisymm fit (Nat.le_of_not_gt full)
    have nz : p ≠ [] := by intro e; rw [e] at len; simp at len
    let c := p.getLast?.getD 0
    have dec : eval p x = eval p.dropLast x + x^q.lower.length*c := by
      have e := snoc p.dropLast (p.getLast nz) x
      rw [List.dropLast_concat_getLast, sz] at e
      simpa [c,List.getLast?_eq_some_getLast nz] using e
    have qx : eval q.coefficients x = eval q.lower x + x^q.lower.length := by
      simp [coefficients, snoc]
    obtain ⟨size,t,ht⟩ := cancel_ok c m x p.dropLast q.lower sz
    refine ⟨size.trans (Nat.min_eq_left (by omega : q.degree ≤ r.length+1)).symm,t,?_⟩
    change a + (x-root)*eval r x -
      (eval q.coefficients x*c + eval (cancel c m p.dropLast q.lower) x) = _
    grind

def evalAt (root : Nat → Int) : Poly → Nat → Int → Int
  | [], _, _ => 0
  | a :: p, i, x => a+(x-root i)*evalAt root p (i+1) x
private theorem evalAt_zero (p : Poly) (i : Nat) (x : Int) :
    evalAt (fun _ => 0) p i x = eval p x := by
  induction p generalizing i <;> simp_all [evalAt, eval]
def sweep (next : α → Nat → Int → α) (init : α) (p : Poly) (i : Nat) :=
  (p.zipIdx i).reverse.foldl (fun s t => next s t.2 t.1) init
private theorem sweep_cons (next : α → Nat → Int → α) (init : α) (p : Poly) (i : Nat) (a : Int) :
    sweep next init (a::p) i = next (sweep next init p (i+1)) i a := by
  simp [sweep, List.zipIdx_cons]

/-- 通常の除算。商も低次から並べ、次数を越える零を格納しない。 -/
private def divStep (q : Monic) (s : Poly × Poly) (_ : Nat) (a : Int) :=
  let y := q.step 0 0 a s.2
  (if s.2.length < q.degree then s.1 else y.1 :: s.1, y.2)
def divMod (q : Monic) (p : Poly) := sweep q.divStep ([],[]) p 0
private theorem div_spec (q : Monic) (p : Poly) (i : Nat) :
    let s := sweep q.divStep ([],[]) p i
    s.1.length = p.length - q.degree ∧ s.2.length = min q.degree p.length ∧
      ∀ x, eval p x = eval q.coefficients x * eval s.1 x + eval s.2 x := by
  induction p generalizing i with
  | nil => simp [sweep, eval]
  | cons a p ih =>
    let s := sweep q.divStep ([],[]) p (i+1)
    obtain ⟨u,v,e⟩ := ih (i+1)
    have lu : s.1.length = p.length - q.degree := u
    have lv : s.2.length = min q.degree p.length := v
    have eq (x : Int) : eval p x = eval q.coefficients x * eval s.1 x + eval s.2 x := e x
    let z := q.step 0 0 a s.2
    have fit : s.2.length ≤ q.degree := by omega
    have len : z.2.length = min q.degree (s.2.length+1) := (step_ok q 0 0 a 0 _ fit).1
    have stepEq (x : Int) :
        a + x*eval s.2 x = eval q.coefficients x*z.1 + eval z.2 x := by
      have t := (step_ok q 0 0 a x _ fit).2
      simpa [z, Int.sub_eq_zero] using t
    rw [sweep_cons]
    change (q.divStep s i a).1.length = _ ∧ (q.divStep s i a).2.length = _ ∧ _
    simp only [divStep, List.length_cons]
    refine ⟨?_, by change z.2.length = _; omega, ?_⟩
    · split <;> (try simp) <;> omega
    · intro x
      have a1 := eq x
      have a2 := stepEq x
      change eval (a::p) x = eval q.coefficients x *
        eval (if s.2.length < q.degree then s.1 else z.1::s.1) x + eval z.2 x
      rw [eval]
      split
      · next short =>
        have zero : s.1 = [] := List.eq_nil_of_length_eq_zero (by omega)
        have digit : z.1 = 0 := by simp [z, step, short]
        rw [zero,eval] at a1 ⊢
        grind
      · rw [eval]; grind

theorem divMod_exact (q : Monic) (p : Poly) :
    (q.divMod p).1.length = p.length - q.degree ∧
    (q.divMod p).2.length = min q.degree p.length ∧
    ∀ x, eval p x = eval q.coefficients x * eval (q.divMod p).1 x + eval (q.divMod p).2 x :=
  q.div_spec p 0

/-- 要求された時だけ二段目の余りを更新する。積 Q² の展開は不要。 -/
private def next (q : Monic) (m : Int) (root : Nat → Int) (two : Bool)
    (s : Poly × Poly) (i : Nat) (a : Int) : Poly × Poly :=
  let z := q.step m (root i) a s.2
  (if two then (q.step m (root i) z.1 s.1).2 else [], z.2)
def remainder (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) : Poly :=
  (sweep (q.next m root false) ([],[]) p 0).2
def squarePass (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) : Poly × Poly :=
  sweep (q.next m root true) ([],[]) p 0
/-- 下降階乗基底の係数を降順に受け取り、下位 t ビットで Q² の除算を一巡する。 -/
def squarePassLow (q : Monic) (t : Nat) (inputs : List (Int × Nat)) :=
  let mask := 2^t-1
  let pass := q.next (W t) (fun i => ↑(i &&& mask : Nat)) true
  inputs.foldl (fun z (a,i) => pass z i ↑(a.toNat &&& mask : Nat)) ([],[])
private theorem same (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) (i : Nat) :
    (sweep (q.next m root true) ([],[]) p i).2 = (sweep (q.next m root false) ([],[]) p i).2 := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => simp only [sweep_cons, next, ih]
private theorem square_spec (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) (i : Nat) :
    let z := sweep (q.next m root true) ([],[]) p i
    z.1.length ≤ q.degree ∧ z.2.length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p i x -
      (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) := by
  induction p generalizing i with
  | nil => exact ⟨Nat.zero_le _,Nat.zero_le _,[],by simp [eval,evalAt,sweep]⟩
  | cons a p ih =>
    let z := sweep (q.next m root true) ([],[]) p (i+1)
    obtain ⟨u,v,s,e⟩ := ih (i+1)
    let l := q.step m (root i) a z.2
    let t := q.step m (root i) l.1 z.1
    have lo (x : Int) := step_ok q m (root i) a x z.2 v
    have hi (x : Int) := step_ok q m (root i) l.1 x z.1 u
    rw [sweep_cons]
    refine ⟨?_, ?_, push (-(root i)) 1 t.1 s, ?_⟩
    · exact Nat.le_trans (Nat.le_of_eq (hi 0).1) (Nat.min_le_left ..)
    · exact Nat.le_trans (Nat.le_of_eq (lo 0).1) (Nat.min_le_left ..)
    · intro x
      obtain ⟨b,hb⟩ := e x
      obtain ⟨c,hc⟩ := (lo x).2
      obtain ⟨d,hd⟩ := (hi x).2
      refine ⟨(x-root i)*b + c + eval q.coefficients x*d, ?_⟩
      change evalAt root p (i+1) x -
        (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) = _ at hb
      change a+(x-root i)*eval z.2 x - (eval q.coefficients x*l.1 + eval l.2 x) = _ at hc
      change l.1+(x-root i)*eval z.1 x - (eval q.coefficients x*t.1 + eval t.2 x) = _ at hd
      change evalAt root (a::p) i x - (eval q.coefficients x *
        (eval q.coefficients x * eval (push (-(root i)) 1 t.1 s) x + eval t.2 x) + eval l.2 x) = _
      rw [evalAt, eval_push]
      grind

theorem squarePass_exact (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    let z := q.squarePass m root p
    z.1.length ≤ q.degree ∧ z.2.length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p 0 x -
      (eval q.coefficients x * (eval q.coefficients x * eval s x + eval z.1 x) + eval z.2 x) :=
  q.square_spec m root p 0
theorem remainder_exact (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    (q.remainder m root p).length ≤ q.degree ∧ ∃ s : Poly, ∀ x,
      m ∣ evalAt root p 0 x - (eval q.coefficients x * eval s x + eval (q.remainder m root p) x) := by
  unfold remainder
  generalize 0 = i
  induction p generalizing i with
  | nil => exact ⟨Nat.zero_le _, [], by simp [eval,evalAt,sweep]⟩
  | cons a p ih =>
    let r := (sweep (q.next m root false) ([],[]) p (i+1)).2
    obtain ⟨le,s,e⟩ := ih (i+1)
    let z := q.step m (root i) a r
    have ok (x : Int) := step_ok q m (root i) a x r le
    rw [sweep_cons]
    refine ⟨Nat.le_trans (Nat.le_of_eq (ok 0).1) (Nat.min_le_left ..), push (-(root i)) 1 z.1 s, ?_⟩
    intro x
    obtain ⟨b,hb⟩ := e x
    obtain ⟨c,hc⟩ := (ok x).2
    change evalAt root p (i+1) x - (eval q.coefficients x * eval s x + eval r x) = _ at hb
    change a+(x-root i)*eval r x - (eval q.coefficients x*z.1 + eval z.2 x) = _ at hc
    refine ⟨(x-root i)*b+c, ?_⟩
    change evalAt root (a::p) i x - (eval q.coefficients x * eval (push (-(root i)) 1 z.1 s) x +
      eval z.2 x) = _
    rw [evalAt,eval_push]
    grind

theorem square_remainder (q : Monic) (m : Int) (root : Nat → Int) (p : Poly) :
    (q.squarePass m root p).2 = q.remainder m root p := same ..
theorem reduction (q : Monic) (p : Poly) (w : Nat) (x : Int) (h : W w ∣ eval q.coefficients x) :
    W w ∣ eval p x - eval (q.remainder (W w) (fun _ => 0) p) x := by
  obtain ⟨s,e⟩ := (q.remainder_exact (W w) (fun _ => 0) p).2
  have a := e x
  rw [evalAt_zero] at a
  obtain ⟨u,hu⟩ := Int.dvd_add a (Int.dvd_mul_of_dvd_left h : W w ∣ eval q.coefficients x * eval s x)
  exact ⟨u, by omega⟩
private theorem step_range (q : Monic) (root a : Int) (r : Poly) {m : Int} (pos : 0 < m) :
    ∀ b ∈ (q.step m root a r).2, 0 ≤ b ∧ b < m := by
  have range (c : Int) : 0 ≤ c%m ∧ c%m < m :=
    ⟨Int.emod_nonneg _ (Int.ne_of_gt pos), Int.emod_lt_of_pos _ pos⟩
  have bounded (c : Int) (p t : Poly) : ∀ b ∈ cancel c m p t, 0 ≤ b ∧ b < m := by
    induction p generalizing t with
    | nil => simp [cancel]
    | cons d p ih =>
      cases t with
      | nil => simp [cancel]
      | cons y t => rw [cancel, List.forall_mem_cons]; exact ⟨range _, ih t⟩
  unfold step
  dsimp only
  split
  · simpa using fun b (_ : b ∈ push (-root) 1 a r) => range b
  · exact bounded _ _ _

theorem square_range (q : Monic) {m : Int} (pos : 0 < m) (root : Nat → Int) (p : Poly) :
    let z := q.squarePass m root p
    ∀ b ∈ z.1 ++ z.2, 0 ≤ b ∧ b < m := by
  cases p with
  | nil => simp [squarePass,sweep]
  | cons a p =>
    simp only [squarePass, sweep_cons, next, ite_true, List.mem_append]
    intro b hb
    rcases hb with l | r
    · exact step_range _ _ _ _ pos _ l
    · exact step_range _ _ _ _ pos _ r

theorem source_steps (p : Poly) (i : Nat) : (p.zipIdx i).reverse.length = p.length := by simp

/-- (X-a)Q を最高係数 1 を除いた形で作る。 -/
def timesLinear (q : Monic) (a : Int) : Monic := ⟨(push (-a) 1 0 q.coefficients).dropLast⟩
private theorem timesLinear_eq (q : Monic) (a : Int) :
    (q.timesLinear a).coefficients = push (-a) 1 0 q.coefficients := by
  suffices ∀ (p : Poly) (c : Int), (push (-a) 1 c (p++[1])).dropLast ++ [1] =
      push (-a) 1 c (p++[1]) from this _ _
  intro p c
  induction p generalizing c with
  | nil => simp [push]
  | cons b p ih =>
    rw [List.cons_append, push]
    have nz : push (-a) 1 (1*b) (p ++ [1]) ≠ [] := by
      intro h
      have l := length_push (p++[1]) (-a) 1 (1*b)
      rw [h] at l; simp at l
    rw [List.dropLast_cons_of_ne_nil nz, List.cons_append, ih]

theorem timesLinear_degree (q : Monic) (a : Int) :
    (q.timesLinear a).degree = q.degree+1 := by
  have := congrArg List.length (timesLinear_eq q a)
  simp only [length_push, coefficients, List.length_append, List.length_cons, List.length_nil] at this
  unfold degree
  omega

/-- X(X−1) は全整数で偶数。幅 w に対してその w 乗で割った余りだけを残せる。 -/
def nullPoly : Nat → Monic
  | 0 => ⟨[]⟩
  | w+1 => ((nullPoly w).timesLinear 1).timesLinear 0
theorem null_degree (w : Nat) : (nullPoly w).degree = 2*w := by
  induction w with
  | zero => rfl
  | succ w ih => rw [nullPoly, timesLinear_degree, timesLinear_degree, ih]; omega
theorem null_zero (w : Nat) (x : Int) : W w ∣ eval (nullPoly w).coefficients x := by
  induction w with
  | zero => simp [W]
  | succ w ih =>
    have even : (2 : Int) ∣ x*(x-1) := by
      by_cases h : (2 : Int) ∣ x
      · exact Int.dvd_mul_of_dvd_left h
      · exact Int.dvd_mul_of_dvd_right (by omega)
    rw [nullPoly, timesLinear_eq, timesLinear_eq, eval_push, eval_push, W, Int.pow_succ]
    obtain ⟨a,ha⟩ := ih
    obtain ⟨b,hb⟩ := even
    refine ⟨a*b, ?_⟩
    unfold W at ha
    grind
end Monic

def shorten (w : Nat) (p : Poly) :=
  if p.length ≤ 2*w then p else (Monic.nullPoly w).remainder (W w) (fun _ => 0) p
theorem shorten_length (w : Nat) (p : Poly) : (shorten w p).length ≤ 2*w := by
  unfold shorten
  split
  · assumption
  · rw [← Monic.null_degree w]; exact (Monic.remainder_exact ..).1
theorem shorten_correct (w : Nat) (p : Poly) (x : Int) :
    W w ∣ eval p x - eval (shorten w p) x := by
  unfold shorten
  split
  · simp
  · exact Monic.reduction _ _ _ _ (Monic.null_zero ..)
end Dyadic

-- Tree
namespace Dyadic
/-! ## 位数を記録する木
jump は同じ重複度で連続する分岐をまとめる。外側は中心までの距離、
内側は残りの木だけが必要になる。gain は先に取り出した共通因子の指数。
-/
structure Jump where
  center : Int
  mult : Nat
  depth : Nat
  hm : 0 < mult
  hd : 0 < depth
  deriving Repr, DecidableEq
def Jump.paid (j : Jump) := j.mult * j.depth

inductive Tree where
  | flat (order : Nat)
  | fork (gain : Nat) (even odd : Tree)
  | jump (gain : Nat) (block : Jump) (child : Tree)
  deriving Repr, BEq

namespace Tree
def orderAt : Tree → Int → Nat
  | .flat v, _ => v
  | .fork g l r, x => g + (if x % 2 = 0 then l.orderAt (x / 2) else r.orderAt (x / 2))
  | .jump g j child, x =>
    let z := x - j.center
    g + (if W j.depth ∣ z then j.paid + child.orderAt (z / W j.depth)
         else j.mult * z.trailingZeros)
def raiseBy (s : Nat) : Tree → Tree
  | .flat v => .flat (s+v)
  | .fork g l r => .fork (s+g) l r
  | .jump g j t => .jump (s+g) j t
theorem order_raise (s : Nat) (t : Tree) (x : Int) :
    (t.raiseBy s).orderAt x = s + t.orderAt x := by
  cases t <;> simp [raiseBy, orderAt, Nat.add_assoc]
def join : Tree → Tree → Tree
  | .flat a, .flat b => if a = b then .flat a else .fork 0 (.flat a) (.flat b)
  | l, r => .fork 0 l r
theorem order_join (l r : Tree) (x : Int) :
    (join l r).orderAt x =
    if x % 2 = 0 then l.orderAt (x / 2) else r.orderAt (x / 2) := by
  cases l <;> cases r <;> simp [join, orderAt]
  split <;> simp_all [orderAt]
end Tree

/-- 位数の上限と全精度での意味を一つの不変条件にまとめる。 -/
def Represents (n : Nat) (p : Poly) (t : Tree) : Prop :=
  ∀ x k, k ≤ t.orderAt x ↔ k ≤ n ∧ W k ∣ eval p x

theorem Tree.scaled {n s : Nat} (le : s ≤ n) {v : Nat} {z : Int}
    (spec : ∀ k, k ≤ v ↔ k ≤ n-s ∧ W k ∣ z) (k : Nat) : k ≤ s+v ↔ k ≤ n ∧ W k ∣ W s * z := by
  rw [← Nat.sub_le_iff_le_add',factor_shift,spec]
  exact and_congr_left fun _ => by omega

/-! ### 低精度の問い合わせと残余座標 -/
def Jump.width (j : Jump) (k : Nat) := (k+j.mult-1)/j.mult
theorem Jump.width_le (j : Jump) (k i : Nat) : j.width k ≤ i ↔ k ≤ j.mult*i := by
  have h := Nat.div_lt_iff_lt_mul (x := k+j.mult-1) (y := i+1) j.hm
  rw [Nat.succ_mul, Nat.mul_comm i] at h
  have := j.hm
  unfold width
  omega
theorem Jump.shallow (j : Jump) (t : Tree) (x : Int) {k : Nat} (le : k ≤ j.paid) :
    k ≤ (Tree.jump 0 j t).orderAt x ↔ W (j.width k) ∣ x-j.center := by
  rw [Tree.orderAt]
  simp only [Nat.zero_add]
  split
  · next h => exact iff_of_true (by omega) (weaken ((j.width_le _ _).mpr le) h)
  · next h =>
    have nz : x-j.center ≠ 0 := fun e => h (by rw [e]; simp)
    rw [← tz_iff nz, j.width_le]

theorem Jump.deep (j : Jump) (t : Tree) (x : Int) {k : Nat} (gt : j.paid < k) :
    k ≤ (Tree.jump 0 j t).orderAt x ↔ W j.depth ∣ x-j.center ∧
      k-j.paid ≤ t.orderAt ((x-j.center) / W j.depth) := by
  rw [Tree.orderAt]
  simp only [Nat.zero_add]
  split
  · next h => rw [and_iff_right h, Nat.sub_le_iff_le_add']
  · next h =>
    have nz : x-j.center ≠ 0 := fun e => h (by rw [e]; simp)
    have b : (x-j.center).trailingZeros < j.depth :=
      Nat.lt_of_not_ge (fun e => h ((tz_iff nz _).mp e))
    have bound : j.mult * (x-j.center).trailingZeros ≤ j.paid :=
      Nat.mul_le_mul_left _ (Nat.le_of_lt b)
    simp only [h, false_and, iff_false]; omega

private theorem Jump.offset (j : Jump) (g : Nat) (t : Tree) (x : Int) (k : Nat) :
    k ≤ (Tree.jump g j t).orderAt x ↔ k-g ≤ (Tree.jump 0 j t).orderAt x := by
  simp only [Tree.orderAt, Nat.zero_add, Nat.sub_le_iff_le_add']
private theorem coset_mod (a x : Int) (d : Nat) : W d ∣ x - (a % W d) ↔ W d ∣ x - a := by
  apply shadow
  have e := Int.emod_add_mul_ediv a (W d)
  exact ⟨a / W d, by omega⟩

/-- k ビットが確定したら、その先の枝を調べない。 -/
def Tree.query : Tree → Nat → Int → Bool
  | .flat v, k, _ => decide (k ≤ v)
  | .fork g l r, k, x =>
    if k ≤ g then true else if x%2 = 0 then l.query (k-g) (x/2) else r.query (k-g) (x/2)
  | .jump g j t, k, x =>
    let b := k-g
    if b ≤ j.paid then decide (W (j.width b) ∣ x-j.center) else
    decide (W j.depth ∣ x-j.center) && t.query (b-j.paid) ((x-j.center) / W j.depth)

theorem Tree.query_iff (t : Tree) (k : Nat) (x : Int) : t.query k x = true ↔ k ≤ t.orderAt x := by
  induction t generalizing k x with
  | flat => simp [query,orderAt]
  | fork g l r il ir =>
    rw [query,orderAt,← Nat.sub_le_iff_le_add']
    split
    · next h => simp [Nat.sub_eq_zero_of_le h]
    · split <;> simp_all
  | jump g j t ih =>
    rw [query,j.offset]
    dsimp only
    split
    · next le => rw [j.shallow _ _ le, decide_eq_true_eq]
    · next no =>
      rw [j.deep _ _ (Nat.lt_of_not_ge no), Bool.and_eq_true, decide_eq_true_eq, ih]

/-! ### 最大深さと格納ノード数
height は葉を除く段数、nodes は葉を含めた格納数。ジャンプも一段で数える。
-/
def Tree.height : Tree → Nat
  | .flat _ => 0
  | .fork _ l r => max l.height r.height + 1
  | .jump _ _ t => t.height+1
def Tree.nodes : Tree → Nat
  | .flat _ => 1
  | .fork _ l r => l.nodes+r.nodes+1
  | .jump _ _ t => t.nodes+1
theorem Tree.height_raise (g : Nat) (t : Tree) :
    (t.raiseBy g).height = t.height := by cases t <;> rfl
theorem Tree.height_join (l r : Tree) : (l.join r).height ≤ max l.height r.height + 1 := by
  cases l <;> cases r <;> simp [join,height]
  split <;> simp [height]

def Coset.compose (a b : Coset) : Coset := ⟨a.base + W a.bits * b.base, a.bits+b.bits⟩
private def Coset.coord (a : Coset) (x : Int) := (x-a.base) / W a.bits
private theorem Coset.composed (a b : Coset) (x : Int) :
    (a.compose b).Contains x ↔ a.Contains x ∧ b.Contains (a.coord x) := by
  simp only [Contains,compose,coord,show W (a.bits+b.bits) = W a.bits * W b.bits from Int.pow_add ..]
  constructor
  · rintro ⟨q,h⟩
    have e : x-a.base = W a.bits * (b.base + W b.bits*q) := by grind
    exact ⟨⟨_,e⟩,q,by rw [e, Int.mul_ediv_cancel_left _ (pow_ne _)]; omega⟩
  · rintro ⟨ok,q,h⟩
    have := congrArg (W a.bits * ·) h
    rw [Int.mul_sub, Int.mul_ediv_cancel' ok] at this
    exact ⟨q,by grind⟩
private theorem Coset.nested (a b : Coset) (x : Int) :
    (a.compose b).coord x = b.coord (a.coord x) := by
  simp only [coord,compose,show W (a.bits+b.bits) = W a.bits * W b.bits from Int.pow_add ..]
  rw [show x-(a.base + W a.bits*b.base) = x-a.base-W a.bits*b.base by omega,← Int.ediv_ediv_of_nonneg (show 0 ≤ W a.bits from Int.le_of_lt (Int.pow_pos (by decide))),
      Int.sub_mul_ediv_left _ _ (pow_ne _)]
private def Tree.gather : Tree → Nat → Coset → List Coset → List Coset
  | .flat v, k, a, rest => if k ≤ v then a :: rest else rest
  | .fork g l r, k, a, rest =>
    if k ≤ g then a :: rest else
    l.gather (k-g) (a.compose ⟨0,1⟩) (r.gather (k-g) (a.compose ⟨1,1⟩) rest)
  | .jump g j t, k, a, rest =>
    let b := k-g
    if b ≤ j.paid then a.compose ⟨j.center % W (j.width b), j.width b⟩ :: rest
    else t.gather (b-j.paid) (a.compose ⟨j.center,j.depth⟩) rest
private theorem Tree.gather_spec (t : Tree) (k : Nat) (a : Coset) (rest : List Coset) (x : Int) :
    (∃ c ∈ t.gather k a rest, c.Contains x) ↔
      a.Contains x ∧ k ≤ t.orderAt (a.coord x) ∨ ∃ c ∈ rest, c.Contains x := by
  induction t generalizing a k rest with
  | flat v => by_cases h : k ≤ v <;> simp [gather,orderAt,h,or_and_right,exists_or]
  | fork g l r il ir =>
    rw [gather,orderAt]
    split
    · next h =>
      simp only [List.mem_cons,or_and_right,exists_or,exists_eq_left]
      exact or_congr (and_iff_left (by omega)).symm Iff.rfl
    · have bit (b : Int) (hb : b=0 ∨ b=1) :
          (Coset.mk b 1).Contains (a.coord x) ↔ a.coord x%2=b := by
        change (2:Int) ∣ a.coord x - b ↔ _
        rw [Int.dvd_iff_emod_eq_zero]; omega
      have div (b : Int) (hb : b=0 ∨ b=1) (h : a.coord x%2=b) :
          (Coset.mk b 1).coord (a.coord x) = a.coord x/2 := by change (a.coord x-b)/2 = _; omega
      rw [il,ir,Coset.composed,Coset.composed,Coset.nested,Coset.nested,bit 0 (.inl rfl),
        bit 1 (.inr rfl),← Nat.sub_le_iff_le_add']
      by_cases b : a.coord x%2=0
      · rw [div 0 (.inl rfl) b]; grind
      · rw [div 1 (.inr rfl) (by omega)]; grind
  | jump g j t ih =>
    rw [gather,j.offset]
    dsimp only
    split
    · next h =>
      simp only [List.mem_cons,or_and_right,exists_or,exists_eq_left,Coset.composed,
        j.shallow t _ h]
      simp only [Coset.Contains,coset_mod]
    · next h =>
      rw [ih,Coset.composed,Coset.nested,j.deep t _ (Nat.lt_of_not_ge h),and_assoc]
      rfl

/-- 外側の座標を持ち回り、答えの合同類を葉で一度だけ書き出す。 -/
def Tree.classes (t : Tree) (k : Nat) := t.gather k ⟨0,0⟩ []
theorem Tree.classes_correct (t : Tree) (k : Nat) (x : Int) :
    (∃ c ∈ t.classes k, c.Contains x) ↔ k ≤ t.orderAt x := by
  rw [classes,gather_spec]
  simp [Coset.coord,Coset.Contains,W]

private theorem seek_classes (t : Tree) (k : Nat) :
    First (fun i => k ≤ t.orderAt i) (nextRoot (t.classes k) 0) := by
  refine (First.select_ok (F := fun c i => c.Contains (0+i)) _
    (fun c _ => c.delay_first 0)).congr ?_
  intro i
  rw [Int.zero_add, Tree.classes_correct]

-- 1 ビット以上をまとめた枝に入れるのは片方の偶奇だけ。
private theorem Jump.parity (j : Jump) (g : Nat) (t : Tree) (x : Int)
    (h : g < (Tree.jump g j t).orderAt x) : (2 : Int) ∣ x - j.center := by
  have a := (j.offset g t x (g+1)).mp h
  rw [Nat.add_sub_cancel_left] at a
  have le : 1 ≤ j.paid := Nat.mul_pos j.hm j.hd
  have bit : 1 ≤ j.width 1 := by
    have e := j.width_le 1 0
    rw [Nat.mul_zero] at e
    omega
  exact weaken (k := 1) bit ((j.shallow t x le).mp a)

/-- want = true で零、false で非零を探す。位数が既に十分なら子を読まない。 -/
def Tree.seek (want : Bool) : Tree → Nat → Option Nat
  | .flat v, k => if decide (k ≤ v) = want then some 0 else none
  | .fork g l r, k =>
    if k ≤ g then (if want then some 0 else none)
    else earlier ((l.seek want (k-g)).map (fun i => 2*i))
                 ((r.seek want (k-g)).map (fun i => 2*i+1))
  | .jump g j t, k =>
    let node := Tree.jump g j t
    if want then nextRoot (node.classes k) 0
    else if k ≤ g then none else some (if node.query k 0 then 1 else 0)

theorem Tree.seek_correct (t : Tree) (k : Nat) (want : Bool) :
    First (fun i => k ≤ t.orderAt i ↔ want = true) (t.seek want k) := by
  induction t generalizing k with
  | flat v => cases want <;> simp [seek, orderAt] <;> split <;> constructor <;> grind
  | fork g l r il ir =>
    rw [seek]
    split
    · next h =>
      cases want <;> simp [orderAt] <;> constructor <;> grind
    · next h =>
      have even := (il (k-g)).map (fun i => 2*i) (by intros; omega)
      have odd := (ir (k-g)).map (fun i => 2*i+1) (by intros; omega)
      apply (even.union odd).congr
      intro j
      rw [orderAt, ← Nat.sub_le_iff_le_add']
      constructor
      · rintro (⟨i, rfl, hi⟩ | ⟨i, rfl, hi⟩)
        · rw [ite_eq_left (by omega), show ((↑(2*i) : Int) / 2) = ↑i by omega]
          exact hi
        · rw [ite_eq_right (by omega), show ((↑(2*i+1) : Int) / 2) = ↑i by omega]
          exact hi
      · intro hj
        rw [show (↑j : Int) / 2 = ↑(j/2) by omega] at hj
        split at hj
        · exact .inl ⟨j/2, by omega, hj⟩
        · exact .inr ⟨j/2, by omega, hj⟩
  | jump g j t _ =>
    let node := Tree.jump g j t
    cases want with
    | true => exact (seek_classes node k).congr (fun _ => by simp [node])
    | false =>
      simp only [seek, query_iff, Bool.false_eq_true, ite_false, iff_false]
      split
      · next h =>
        have all (x : Nat) : k ≤ node.orderAt x := by
          apply (j.offset ..).mpr
          omega
        exact ⟨by simp, fun i hi => (hi (all i)).elim⟩
      · next high =>
        split
        · next atZero =>
          have even := j.parity g t 0 (Nat.lt_of_lt_of_le (Nat.lt_of_not_ge high) atZero)
          have miss : ¬ k ≤ node.orderAt 1 := fun hit => by
            have odd := j.parity g t 1 (Nat.lt_of_lt_of_le (Nat.lt_of_not_ge high) hit)
            omega
          constructor
          · intro i e; cases e; exact miss
          · intro i hi
            refine ⟨1, rfl, ?_⟩
            cases i with
            | zero => exact (hi atZero).elim
            | succ => omega
        · next miss =>
          exact ⟨fun i e => by cases e; exact miss, fun _ _ => ⟨0, rfl, Nat.zero_le _⟩⟩
end Dyadic

-- Jump
namespace Dyadic
/-! ### ジャンプの局所検査
中心 a に平行移動した列 c を調べる。i < m で cᵢ が 2^((m-i)K) の倍数、
cₘ は奇数、それより上は偶数なら、距離の位数 j < K での値の位数は m*j。
-/
def stair (K : Nat) : Nat → Poly → Bool
  | _, [] => false
  | 0, a :: p => decide (a % 2 = 1 ∧ EvenCoeffs p)
  | m+1, a :: p => decide (W ((m+1)*K) ∣ a) && stair K m p
private theorem stair_outer {K m j : Nat} {p : Poly} (ok : stair K m p = true)
    (lt : j < K) {u : Int} (odd : u % 2 = 1) :
    ∃ v : Int, v % 2 = 1 ∧ eval p (W j*u) = W (m*j)*v := by
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => contradiction
    | cons a p =>
      have h : a % 2 = 1 ∧ EvenCoeffs p := of_decide_eq_true ok
      refine ⟨eval (a::p) (W j*u), ?_, by simp [W]⟩
      rw [eval, eval_half _ _ h.2, Int.add_emod, Int.mul_emod, h.1]
      simp
  | succ m ih =>
    cases p with
    | nil => contradiction
    | cons a p =>
      rw [stair, Bool.and_eq_true, decide_eq_true_eq] at ok
      obtain ⟨v, hv, ev⟩ := ih ok.2
      have h := Nat.mul_le_mul_left (m+1) lt
      rw [Nat.mul_succ] at h
      obtain ⟨z, hz⟩ := weaken (show (m+1)*j+1 ≤ (m+1)*K by omega) ok.1
      refine ⟨2*z+u*v, by simp [Int.add_emod, Int.mul_emod, hv, odd], ?_⟩
      rw [eval, ev, hz, Nat.succ_mul, W, Int.pow_succ, Int.pow_add]
      unfold W
      grind

private theorem exact_order {e k : Nat} {v : Int} (odd : v % 2 = 1) : W k ∣ W e*v ↔ k ≤ e := by
  constructor
  · intro d
    by_cases h : k ≤ e
    · exact h
    have z := weaken (show e+1 ≤ k by omega) d
    rw [show W (e+1) = W e * 2 from Int.pow_succ .., Int.mul_dvd_mul_iff_left (pow_ne _)] at z
    omega
  · exact fun h => weaken h (Int.dvd_mul_right ..)

/-- 平行移動では Horner の各段で剰余に戻す。 -/
def affineMod (n : Nat) (a b : Int) : Poly → Poly
  | [] => []
  | c :: p => reduce n (push a b c (affineMod n a b p))
theorem affineMod_ok (n : Nat) (p : Poly) (a b x : Int) :
    W n ∣ eval (affineMod n a b p) x - eval p (a+b*x) := by
  induction p with
  | nil => simp [affineMod, eval]
  | cons c p ih =>
    have e := eval_reduce n (push a b c (affineMod n a b p)) x
    rw [eval_push] at e
    obtain ⟨t,ht⟩ := ih
    obtain ⟨u,hu⟩ := e
    refine ⟨u+(a+b*x)*t, ?_⟩
    rw [affineMod, eval]
    grind

/-- 変数の拡大は 1 走査で済む。倍率が法で零になった先は全部省ける。 -/
private def stretch (n : Nat) (b : Int) : Int → Poly → Poly
  | _, [] => []
  | t, c :: p => if t = 0 then [] else
    (c*t % W n) :: stretch n b (t*b % W n) p
private theorem eval_stretch (p : Poly) (n : Nat) (b t x : Int) :
    W n ∣ eval (stretch n b t p) x - t*eval p (b*x) := by
  induction p generalizing t with
  | nil => simp [eval,stretch]
  | cons c p ih =>
    rw [stretch]
    split
    · next z => simp [eval,z]
    · have a := Int.emod_add_mul_ediv (c*t) (W n)
      have e := Int.emod_add_mul_ediv (t*b) (W n)
      obtain ⟨u,hu⟩ := ih (t*b%W n)
      refine ⟨x*(u - (t*b / W n)*eval p (b*x)) - c*t / W n,?_⟩
      rw [eval, eval]
      grind

def Fits (n m : Nat) (p : Poly) (a : Int) (k : Nat) : Prop :=
  m*k ≤ n ∧ stair k m (affineMod n a 1 p) = true

/-- 中心に平行移動した係数列に x = 2^depth y を代入し、消費した桁を取り除く。 -/
private def Jump.descend (j : Jump) (n : Nat) (q : Poly) :=
  divide j.paid (stretch n (W j.depth) 1 q)
def Jump.inside (j : Jump) (n : Nat) (p : Poly) := j.descend n (affineMod n j.center 1 p)

private theorem integral {n d k : Nat} (le : d ≤ n) (p : Poly) (m : Nat)
    (ok : m = 0 ∨ stair k m p = true) (t : Int) (dt : W (d-m*k) ∣ t) :
    ∀ c ∈ stretch n (W k) t p, W d ∣ c := by
  have mul (i j : Nat) (ge : d ≤ i+j) {x y : Int} (a : W i ∣ x) (b : W j ∣ y) :
      W d ∣ x*y := by
    apply weaken ge
    rw [W,Int.pow_add]
    exact Int.mul_dvd_mul a b
  induction p generalizing m t with
  | nil => simp [stretch]
  | cons x p ih =>
    rw [stretch]
    split
    · simp
    · rw [List.forall_mem_cons]
      cases m with
      | zero =>
        simp only [Nat.zero_mul,Nat.sub_zero] at dt
        refine ⟨(mod_preserves le _).mpr (Int.dvd_mul_of_dvd_right dt),?_⟩
        apply ih 0 (.inl rfl)
        rw [Nat.zero_mul,Nat.sub_zero]
        exact (mod_preserves le _).mpr (Int.dvd_mul_of_dvd_left dt)
      | succ m =>
        have ok := ok.resolve_left (Nat.succ_ne_zero _)
        rw [stair,Bool.and_eq_true,decide_eq_true_eq] at ok
        refine ⟨(mod_preserves le _).mpr (mul _ _ (by omega) ok.1 dt), ih m (.inr ok.2) _ ?_⟩
        rw [mod_preserves (show d-m*k ≤ n by omega)]
        apply weaken (show d-m*k ≤ d-(m+1)*k+k by rw [Nat.succ_mul]; omega)
        rw [W,Int.pow_add]
        exact Int.mul_dvd_mul dt (Int.dvd_refl _)

theorem fits_content {n m k : Nat} {p : Poly} {a : Int} (h : Fits n m p a k) :
    m*k ≤ content (m*k) (stretch n (W k) 1 (affineMod n a 1 p)) :=
  (content_iff ..).mpr ⟨Nat.le_refl _,integral h.1 _ m (.inr h.2) 1 (by simp [W])⟩
theorem Fits.inside_ok {n : Nat} {p : Poly} {j : Jump} {t : Tree}
    (ok : Fits n j.mult p j.center j.depth) (ih : Represents (n-j.paid) (j.inside n p) t) :
    Represents n p (.jump 0 j t) := by
  have inner := fits_content ok
  obtain ⟨le,check⟩ := ok
  intro x k
  let z := x-j.center
  let q := affineMod n j.center 1 p
  have val : W n ∣ eval q z - eval p x := by
    have e := affineMod_ok n p j.center 1 z
    rw [Int.one_mul,show j.center + z = x by unfold z; omega] at e
    exact e
  rw [Tree.orderAt]
  apply Iff.trans _ (and_congr_right (a := k ≤ n) (fun le => shadow (weaken le val)))
  simp only [Nat.zero_add]
  split
  · next inside =>
    have y := Int.mul_ediv_cancel' inside
    have e := eval_divide ((content_iff _ _ _).mp inner).2 (z / W j.depth)
    have eq := eval_stretch q n (W j.depth) 1 (z / W j.depth)
    rw [Int.one_mul, show W j.depth * (z / W j.depth) = z from y] at eq
    rw [show eval (stretch n (W j.depth) 1 q) (z / W j.depth) = _ from e] at eq
    exact (Tree.scaled le (ih _) k).trans (and_congr_right (fun h => shadow (weaken h eq)))
  · next outside =>
    have nz : z ≠ 0 := fun he => outside (show W j.depth ∣ z by rw [he]; simp)
    have lt : z.trailingZeros < j.depth := Nat.lt_of_not_ge fun h =>
      outside ((tz_iff nz _).mp h)
    have odd : (z / W z.trailingZeros) % 2 = 1 := by
      have h := Int.shiftRight_trailingZeros_mod_two nz
      simpa [Int.shiftRight_eq_div_pow, W] using h
    obtain ⟨v, hv, e⟩ := stair_outer check lt odd
    rw [Int.mul_ediv_cancel' (Int.two_pow_trailingZeros_dvd nz)] at e
    rw [show eval q z = _ from e, exact_order hv]
    have bound := Nat.le_trans (Nat.mul_le_mul_left j.mult (Nat.le_of_lt lt)) le
    change k ≤ j.mult * z.trailingZeros ↔ _
    omega

/-- 外部の候補を検査する。各係数の割り切れ方は fits_content から従う。 -/
def checked (n : Nat) (p : Poly) (j : Jump) : Option Poly :=
  let q := affineMod n j.center 1 p
  if j.paid ≤ n ∧ stair j.depth j.mult q = true then some (j.descend n q) else none
theorem checked_ok {n : Nat} {p q : Poly} {j : Jump} (ok : checked n p j = some q) :
    j.paid ≤ n ∧ ∀ t, Represents (n-j.paid) q t → Represents n p (.jump 0 j t) := by
  simp only [checked] at ok
  split at ok
  · next h => cases ok; exact ⟨h.1,fun _ ih => Fits.inside_ok (j:=j) h ih⟩
  · contradiction

/-! ### 中心の提案と検査を分離する
重複度 m は法 2 での最高次数に限られる。補助多項式は m−1 次の Hasse 微分。
最長性の証明は初期中心の選び方に依存しない。
-/

/-- b = binom(i+k,k) を隣の項に更新する。 -/
private def weighted (k : Nat) : Nat → Int → Poly → Poly
  | _, _, [] => []
  | i, b, a :: xs => a*b :: weighted k (i+1) (b * ↑(i+k+1) / ↑(i+1)) xs
private def centerFor (p : Poly) (m n : Nat) (e : Int) : Int :=
  if m = 1 then (Hensel.root p e n).base else
  let k := m-1
  let aux := weighted k 0 1 (p.drop k)
  let v := affine e 2 aux
  let u := divide (content n v) v
  let seed := u.headD 0 % 2
  if eval u seed % 2 = 0 ∧ Hensel.slope u seed % 2 = 1 then
    e + 2 * (Hensel.root u seed (n/m)).base
  else e
private def radius (n : Nat) : Nat → Poly → Nat
  | 0, _ => n
  | _, [] => 0
  | i+1, a :: p => min (valuation n a / (i+1)) (radius n i p)

/-! ### 中心の取り替え
同じ合同類のどの代表でも係数検査の結果は同じ。まず整数上で平行移動を
合成し、法を取る位置を移してもよいことを示す。
-/
private theorem swap_push (t a : Int) (p : Poly) (c u : Int) :
    push t 1 (c+a*u) (push (a+t) 1 u p) = push (a+t) 1 c (push t 1 u p) := by
  induction p generalizing c u with
  | nil => simp only [push,Int.one_mul]; grind
  | cons v p ih =>
    simp only [push,Int.one_mul]
    congr 1
    · grind
    · rw [show u+(a+t)*v = u+t*v+a*v by grind, ih]

theorem compose_shift (t a : Int) (p : Poly) : affine t 1 (affine a 1 p) = affine (a+t) 1 p := by
  have aux (q : Poly) (c : Int) :
      affine t 1 (push a 1 c q) = push (a+t) 1 c (affine t 1 q) := by
    induction q generalizing c with
    | nil => rfl
    | cons u q ih => rw [push, Int.one_mul, affine, ih, swap_push, affine]
  induction p with
  | nil => rfl
  | cons c p ih => rw [affine, aux, ih, affine]
private theorem push_reduce (n : Nat) (a : Int) (p : Poly) (c d : Int)
    (h : c % W n = d % W n) : reduce n (push a 1 c (reduce n p)) = reduce n (push a 1 d p) := by
  induction p generalizing c d with
  | nil => simp [push,reduce,h]
  | cons x p ih =>
    change reduce n (push a 1 c (x%W n :: reduce n p)) = _
    rw [push, push, Int.one_mul, Int.one_mul]
    change _ :: reduce n _ = _ :: reduce n _
    congr 1
    · dsimp only; rw [Int.add_emod, h, Int.mul_emod,Int.emod_emod, ← Int.mul_emod, ← Int.add_emod]
    · exact ih _ _ (Int.emod_emod ..)

theorem shift_reduce (n : Nat) (a : Int) (p : Poly) :
    affineMod n a 1 p = reduce n (affine a 1 p) := by
  induction p with
  | nil => rfl
  | cons c p ih => rw [affineMod, affine, ih, push_reduce n a _ c c rfl]

private theorem stair_reduce {n K m : Nat} (pos : 0<n) (le : m*K ≤ n) (p : Poly) :
    stair K m (reduce n p) = stair K m p := by
  have ev (x : Int) : (2:Int) ∣ x % W n ↔ (2:Int) ∣ x := mod_preserves (k:=1) pos x
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => rfl
    | cons a p =>
      have h : (a%W n)%2 = 1 ↔ a%2 = 1 := by have := ev a; omega
      change stair K 0 (a%W n :: reduce n p) = _
      rw [Bool.eq_iff_iff]
      simp [stair, reduce, EvenCoeffs, h, ev]
      exact ⟨fun H => decide_eq_true H,fun H => of_decide_eq_true H⟩
  | succ m ih =>
    cases p with
    | nil => rfl
    | cons a p =>
      change stair K (m+1) (a%W n :: reduce n p) = _
      rw [Bool.eq_iff_iff]
      simp only [stair, Bool.and_eq_true, decide_eq_true_eq, mod_preserves le, ih (by rw [Nat.succ_mul] at le; omega)]

private theorem stair_translate {K m : Nat} {t : Int} (dt : W K ∣ t)
    {p : Poly} (ok : stair K m p = true) : stair K m (affine t 1 p) = true := by
  have even (q : Poly) (c : Int) (e : EvenCoeffs q) (ec : (2:Int) ∣ c) :
      EvenCoeffs (push t 1 c q) := by
    induction q generalizing c with
    | nil => simpa [EvenCoeffs,push]
    | cons a q ih =>
      obtain ⟨ha,hq⟩ := List.forall_mem_cons.mp e
      rw [push,Int.one_mul]
      exact List.forall_mem_cons.mpr
        ⟨Int.dvd_add ec (Int.dvd_mul_of_dvd_right ha),ih _ hq ha⟩
  have odd (q : Poly) (c : Int) (e : EvenCoeffs q) (ec : c%2=1) :
      stair K 0 (push t 1 c q) = true := by
    cases q with
    | nil => simp [push,stair,EvenCoeffs,ec]
    | cons a q =>
      obtain ⟨ha,hq⟩ := List.forall_mem_cons.mp e
      rw [push,Int.one_mul,stair,decide_eq_true_eq]
      exact ⟨by have : (2:Int) ∣ t*a := Int.dvd_mul_of_dvd_right ha; omega, even q a hq ha⟩
  have step (r : Nat) (q : Poly) (c : Int) (h : stair K r q = true)
      (d : W ((r+1)*K) ∣ c) : stair K (r+1) (push t 1 c q) = true := by
    induction r generalizing q c with
    | zero =>
      cases q with
      | nil => contradiction
      | cons a q =>
        obtain ⟨ha,hq⟩ := of_decide_eq_true h
        rw [push,Int.one_mul,stair,Bool.and_eq_true,decide_eq_true_eq]
        rw [Nat.one_mul] at d ⊢
        exact ⟨Int.dvd_add d (Int.dvd_mul_of_dvd_left dt),odd q a hq ha⟩
    | succ r ih =>
      cases q with
      | nil => contradiction
      | cons a q =>
        rw [stair,Bool.and_eq_true,decide_eq_true_eq] at h
        rw [push,Int.one_mul,stair,Bool.and_eq_true,decide_eq_true_eq]
        refine ⟨Int.dvd_add d ?_,ih _ _ h.2 h.1⟩
        rw [Nat.succ_mul (r+1), Nat.add_comm, W, Int.pow_add]
        exact Int.mul_dvd_mul dt h.1
  induction m generalizing p with
  | zero =>
    cases p with
    | nil => contradiction
    | cons c p =>
      obtain ⟨hc,hp⟩ := of_decide_eq_true ok
      apply odd _ _ _ hc
      clear ok
      induction p with
      | nil => simp [affine,EvenCoeffs]
      | cons a p ih =>
        obtain ⟨ha,hp⟩ := List.forall_mem_cons.mp hp
        exact even _ _ (ih hp) ha
  | succ m ih =>
    cases p with
    | nil => contradiction
    | cons c p =>
      rw [stair,Bool.and_eq_true,decide_eq_true_eq] at ok
      exact step _ _ _ (ih ok.2) ok.1

/-! ### 全中心で最長のジャンプ
最初の中心は自由に選べる。その中心で進める最大の深さを K とする。
さらに深い中心は法 2^K で一致し、次のビットだけが必ず異なる。
-/
def fixedDepth (n m : Nat) (p : Poly) (a : Int) :=
  let q := affineMod n a 1 p
  if stair 0 m q then min (n/m) (radius n m q) else 0
private theorem radius_spec {k n m : Nat} (le : m*k ≤ n) (kn : k ≤ n) (q : Poly) :
    stair k m q = true ↔ stair 0 m q = true ∧ k ≤ radius n m q := by
  induction m generalizing q with
  | zero => cases q <;> simp [stair, radius, kn]
  | succ m ih =>
    cases q with
    | nil => simp [stair]
    | cons a q =>
      have e := ih (by rw [Nat.succ_mul] at le; omega) q
      simp only [stair, Bool.and_eq_true, decide_eq_true_eq, Nat.mul_zero, radius, Nat.le_min,
        Nat.le_div_iff_mul_le (Nat.succ_pos m), valuation_iff, Nat.mul_comm k, le, e]
      simp [W]; grind

theorem fixedDepth_spec {n m k : Nat} (hm : 0<m) (hk : 0<k) (p : Poly) (a : Int) :
    k ≤ fixedDepth n m p a ↔ Fits n m p a k := by
  unfold fixedDepth Fits
  dsimp only
  by_cases le : m*k ≤ n
  · have kn := Nat.le_trans (Nat.le_mul_of_pos_left k hm) le
    rw [radius_spec le kn]
    split <;> simp_all [Nat.le_min,Nat.le_div_iff_mul_le hm,Nat.mul_comm k] <;> omega
  · split <;> simp_all [Nat.le_min,Nat.le_div_iff_mul_le hm,Nat.mul_comm k] <;> omega
private theorem Fits.move {n m k : Nat} {p : Poly} {a b : Int} (hn : 0<n)
    (ha : Fits n m p a k) (eq : W k ∣ b-a) : Fits n m p b k := by
  obtain ⟨le,h⟩ := ha
  refine ⟨le,?_⟩
  rw [shift_reduce, stair_reduce hn le] at h ⊢
  have e := stair_translate eq h
  rwa [compose_shift, show a+(b-a)=b by omega] at e
private theorem Fits.value {n m k : Nat} {p : Poly} {a : Int} (ha : Fits n m p a k) :
    W (m*k) ∣ eval p a := by
  have e := affineMod_ok n p a 1 0
  rw [Int.mul_zero,Int.add_zero] at e
  rw [← shadow (weaken ha.1 e)]
  have h := ha.2
  cases m with
  | zero => simp [W]
  | succ m =>
    cases he : affineMod n a 1 p with
    | nil => simp [eval]
    | cons c q =>
      rw [he,stair,Bool.and_eq_true,decide_eq_true_eq] at h
      simpa [eval] using h.1

theorem Fits.shared {n m k l : Nat} {p : Poly} {a b : Int} (hm : 0<m)
    (ha : Fits n m p a k) (hb : Fits n m p b l) (ge : k ≤ l) : W k ∣ b-a := by
  apply Classical.byContradiction; intro outside
  let z := b-a
  have nz : z ≠ 0 := fun h => outside (show W k ∣ z by rw [h]; simp)
  have lt : z.trailingZeros < k := Nat.lt_of_not_ge fun h => outside ((tz_iff nz _).mp h)
  have odd : (z / W z.trailingZeros) % 2 = 1 := by
    simpa [Int.shiftRight_eq_div_pow, W] using Int.shiftRight_trailingZeros_mod_two nz
  obtain ⟨v, hv, e⟩ := stair_outer ha.2 lt odd
  rw [Int.mul_ediv_cancel' (Int.two_pow_trailingZeros_dvd nz)] at e
  have d := affineMod_ok n p a 1 z
  rw [Int.one_mul,show a+z=b by unfold z; omega,e] at d
  have le := (exact_order hv).mp ((shadow (weaken hb.1 d)).mpr hb.value)
  exact Nat.not_lt_of_ge le (Nat.mul_lt_mul_of_pos_left (by omega) hm)

private def improve (n m : Nat) (p : Poly) : Nat → Int → Nat → Int × Nat
  | 0, a, k => (a,k)
  | fuel+1, a, k =>
    if n/m ≤ k then (a,k) else
    let b := a + W k
    let l := fixedDepth n m p b
    if k < l then improve n m p fuel b l else (a,k)
def longest (n m : Nat) (p : Poly) (a : Int) :=
  let k := fixedDepth n m p a
  improve n m p (n/m-k) a k
theorem longest_spec {n m : Nat} (hm : 0<m) (p : Poly) (seed : Int) :
    let z := longest n m p seed
    (0 < z.2 → Fits n m p z.1 z.2) ∧ ∀ b l, Fits n m p b l → l ≤ z.2 := by
  suffices ∀ fuel a k, k = fixedDepth n m p a → n/m ≤ k+fuel →
      let z := improve n m p fuel a k
      (0 < z.2 → Fits n m p z.1 z.2) ∧ ∀ b l, Fits n m p b l → l ≤ z.2 by
    exact this _ _ _ rfl (by omega)
  intro fuel
  induction fuel with
  | zero =>
    intro a k _eq pay
    refine ⟨fun h => (fixedDepth_spec hm h p a).mp (Nat.le_of_eq _eq), ?_⟩
    intro b l hb
    have le := (Nat.le_div_iff_mul_le hm).mpr (by rw [Nat.mul_comm]; exact hb.1)
    change l ≤ k
    omega
  | succ fuel ih =>
    intro a k eq pay
    have ok (h : 0<k) := (fixedDepth_spec hm h p a).mp (Nat.le_of_eq eq)
    rw [improve]
    dsimp only
    split
    · next done =>
      refine ⟨ok,fun b l hb => Nat.le_trans ((Nat.le_div_iff_mul_le hm).mpr ?_) done⟩
      rw [Nat.mul_comm]; exact hb.1
    · split
      · next more => exact ih _ _ rfl (by omega)
      · next stop =>
        refine ⟨ok,?_⟩
        intro b l hb
        change l ≤ k
        apply Nat.le_of_not_gt; intro too
        have deeper : k+1 ≤ l := by omega
        have hn := Nat.lt_of_lt_of_le (Nat.mul_pos hm (by omega)) hb.1
        have d : W k ∣ b-a := by
          by_cases z : k=0
          · simp [z,W]
          · exact (ok (by omega)).shared hm hb (by omega)
        obtain ⟨t,ht⟩ := d
        have fit := (fixedDepth_spec hm (Nat.succ_pos k) p b).mp
          (Nat.le_trans deeper ((fixedDepth_spec hm (by omega) p b).mpr hb))
        by_cases e : t%2 = 0
        · have near : W (k+1) ∣ a-b :=
            ⟨-(t/2), by rw [W,Int.pow_succ,Int.mul_assoc,Int.mul_neg,
              show 2*(t/2)=t by omega]; unfold W at ht; grind⟩
          have := (fixedDepth_spec hm (Nat.succ_pos k) p a).mpr (fit.move hn near)
          omega
        · apply stop
          apply (fixedDepth_spec hm (Nat.succ_pos k) p (a+W k)).mpr
          apply fit.move hn
          refine ⟨-(t/2),?_⟩
          unfold W at ht ⊢
          rw [Int.pow_succ,Int.mul_assoc,Int.mul_neg, show 2*(t/2)=t-1 by omega]
          grind

def offer (n m : Nat) (p : Poly) (a : Int) : Option Jump :=
  if hm : 0 < m then
    let z := longest n m p a
    if hk : 0 < z.2 then some ⟨z.1 % W z.2,m,z.2,hm,hk⟩ else none
  else none
theorem offer_spec {n m : Nat} (hm : 0<m) (p : Poly) (a : Int) :
    match offer n m p a with
    | none => ∀ b k, Fits n m p b k → k = 0
    | some j => j.mult = m ∧ Fits n m p j.center j.depth ∧
        (∀ b k, Fits n m p b k → k ≤ j.depth) ∧ ∃ q, checked n p j = some q := by
  have h := longest_spec (n:=n) hm p a
  unfold offer
  rw [dite_eq_left hm]
  dsimp only
  by_cases pos : 0 < (longest n m p a).2
  · rw [dite_eq_left pos]
    let z := longest n m p a
    have f0 := h.1 pos
    have e := Int.emod_add_mul_ediv z.1 (W z.2)
    have d : W z.2 ∣ z.1 % W z.2 - z.1 := ⟨-(z.1 / W z.2),by rw [Int.mul_neg];omega⟩
    have f := f0.move (Nat.lt_of_lt_of_le (Nat.mul_pos hm pos) f0.1) d
    unfold z at f
    refine ⟨rfl,f,h.2,?_⟩
    simp only [checked,Jump.paid, f.1,f.2,true_and,ite_true]
    exact ⟨_,rfl⟩
  · rw [dite_eq_right pos]
    intro b k fit
    have := h.2 b k fit
    omega

private theorem identifies {n : Nat} {p : Poly} {j : Jump}
    (fit : Fits n j.mult p j.center j.depth) :
    let e := p.headD 0 % 2
    topOdd p - 1 = j.mult ∧ j.mult ≤ n ∧ eval p e % 2 = 0 ∧ eval p (1-e) % 2 ≠ 0 := by
  have hn := Nat.lt_of_lt_of_le (Nat.mul_pos j.hm j.hd) fit.1
  have order (m : Nat) (q : Poly) (s : stair 0 m q = true) : topOdd q = m+1 := by
    induction m generalizing q with
    | zero =>
      cases q with
      | nil => contradiction
      | cons a q =>
        have ⟨odd,ev⟩ := of_decide_eq_true s
        have low (v : Poly) (h : EvenCoeffs v) : topOdd v = 0 := by
          induction v with
          | nil => rfl
          | cons b v ih =>
            obtain ⟨hb,hv⟩ := List.forall_mem_cons.mp h
            simp [topOdd,ih hv,show b%2≠1 by omega]
        simp [topOdd,low q ev,odd]
    | succ m ih =>
      cases q with
      | nil => contradiction
      | cons a q =>
        rw [stair,Bool.and_eq_true] at s
        simp [topOdd,ih _ s.2]
  have f0 : Fits n j.mult p j.center 0 := by
    have s := radius_spec fit.1 (Nat.le_trans (Nat.le_mul_of_pos_left _ j.hm) fit.1) (affineMod n j.center 1 p)
    exact ⟨by simp,(s.mp fit.2).1⟩
  have raw := (f0.move (b:=0) hn (by simp [W])).2
  have noop (q : Poly) : affine 0 1 q = q := by
    have step (xs : Poly) (c : Int) : push 0 1 c xs = c::xs := by
      induction xs generalizing c <;> simp_all [push]
    induction q <;> simp_all [affine]
  rw [shift_reduce,stair_reduce hn (by simp),noop] at raw
  have parity (x : Int) : (2:Int) ∣ eval p x ↔ (2:Int) ∣ x-j.center := by
    constructor
    · intro zero
      by_cases h : (2:Int) ∣ x-j.center
      · exact h
      obtain ⟨v,hv,e⟩ := stair_outer fit.2 (j.hd) (u:=x-j.center) (by omega)
      simp only [Nat.mul_zero, W,Int.pow_zero,Int.one_mul] at e
      have z := affineMod_ok n p j.center 1 (x-j.center)
      rw [Int.one_mul,show j.center+(x-j.center)=x by omega,e] at z
      have : (2:Int) ∣ v := (shadow (weaken (k:=1) hn z)).mpr zero
      omega
    · intro h
      have one := (fixedDepth_spec j.hm (by decide : 0<1) p j.center).mp
        (Nat.le_trans j.hd ((fixedDepth_spec j.hm j.hd p j.center).mpr fit))
      exact weaken (k:=1) (by rw [Nat.mul_one]; exact j.hm) (one.move (b:=x) hn h).value
  have z := parity 0
  rw [show eval p 0 = p.headD 0 by cases p <;> simp [eval]] at z
  have a := parity (p.headD 0 % 2)
  have b := parity (1-p.headD 0 % 2)
  have le := Nat.le_trans (Nat.le_mul_of_pos_right _ j.hd) fit.1
  exact ⟨by rw [order _ _ raw,Nat.add_sub_cancel],le,by omega,by omega⟩

def propose (n : Nat) (p : Poly) : Option Jump :=
  let m := topOdd p - 1
  let e := p.headD 0 % 2
  if 0<m ∧ m≤n ∧ eval p e % 2 = 0 ∧ eval p (1-e) % 2 ≠ 0 then
    offer n m p (centerFor p m n e)
  else none

/-- 重複度も中心も呼び出し側で選ばなくてよい。 -/
theorem propose_spec (n : Nat) (p : Poly) :
    match propose n p with
    | none => ∀ j : Jump, ¬Fits n j.mult p j.center j.depth
    | some j => Fits n j.mult p j.center j.depth ∧ (∃ q, checked n p j = some q) ∧
        ∀ b : Jump, Fits n b.mult p b.center b.depth → b.depth ≤ j.depth := by
  unfold propose
  dsimp only
  by_cases pass : 0<topOdd p-1 ∧ topOdd p-1≤n ∧ eval p (p.headD 0%2)%2=0 ∧
      eval p (1-p.headD 0%2)%2≠0
  · rw [ite_eq_left pass]
    have h := offer_spec (n:=n) pass.1 p (centerFor p (topOdd p-1) n (p.headD 0%2))
    cases e : offer n (topOdd p-1) p (centerFor p (topOdd p-1) n (p.headD 0%2)) with
    | none =>
      rw [e] at h
      intro j fit
      have d := h j.center j.depth (by rw [(identifies fit).1]; exact fit)
      exact Nat.ne_of_gt j.hd d
    | some j =>
      rw [e] at h
      obtain ⟨eq,fit,best,hq⟩ := h
      refine ⟨by rw [eq]; exact fit,hq,fun b hb => best b.center _ ?_⟩
      rw [(identifies hb).1]
      exact hb
  · rw [ite_eq_right pass]
    intro j h
    have info := identifies h
    exact pass ⟨info.1.symm ▸ j.hm,by rw [info.1];exact info.2.1,info.2.2⟩

end Dyadic

-- Roots
namespace Dyadic
/-! ## 根の木の構築
build から grow に進む。各分岐の補題を grow_spec でまとめる。
-/
/-- 定数項の検査は他の係数がすべて偶数のときに限る。 -/
private def peel (next : Poly → Tree) (p : Poly) : Tree :=
  if (2 : Int) ∣ p.headD 0 then Tree.raiseBy 1 (next (p.map (· / 2))) else .flat 0
private theorem peel_ok {n : Nat} {next : Poly → Tree}
    (ih : ∀ p, Represents n p (next p)) (p : Poly) (h : EvenCoeffs p.tail) :
    Represents (n+1) p (peel next p) := by
  intro x k
  rw [peel]
  split
  · next he =>
    have allEven : EvenCoeffs p := by
      cases p with
      | nil => simp [EvenCoeffs]
      | cons c p => exact List.forall_mem_cons.mpr ⟨he, h⟩
    rw [Tree.order_raise, eval_half p x allEven]
    exact Tree.scaled (n:=n+1) (s:=1) (by omega) (ih _ x) k
  · next ho =>
    have odd := mt (eval_parity p x h).mp ho
    cases k with
    | zero => simp [W, Tree.orderAt]
    | succ k =>
      have no : ¬ W (k+1) ∣ eval p x := fun d => odd (weaken (k := 1) (by omega) d)
      simp [Tree.orderAt, no]

/-! ### 片方の偶奇に単根が一つだけある場合
Hensel の一意性をそのまま使い、係数全体の平行移動を省く。
-/
private def simple (n : Nat) (p : Poly) : Option Tree :=
  let e := p.headD 0 % 2
  if eval p e % 2 = 0 ∧ Hensel.slope p e % 2 = 1 ∧ eval p (1-e) % 2 ≠ 0 then
    let a := (Hensel.root p e (n+1)).base
    some (.jump 0 ⟨a, 1, n+1, by decide, by omega⟩ (.flat 0))
  else none
private theorem simple_ok {p : Poly} {n : Nat} {t : Tree} (ok : simple n p = some t) :
    Represents (n+1) p t ∧ t.height ≤ n+1 := by
  let e := p.headD 0 % 2
  unfold simple at ok
  dsimp only at ok
  split at ok
  · next h =>
    cases ok
    refine ⟨?_,Nat.succ_le_succ (Nat.zero_le _)⟩
    have seed : Hensel.Good p 2 e 1 := by unfold e; constructor <;> omega
    have unique (k : Nat) (pos : 0 < k) (x : Int) :
        (Hensel.root p e k).Contains x ↔ W k ∣ eval p x := by
      rw [Hensel.root_iff seed pos]
      refine and_iff_right_of_imp (fun root => ?_)
      have even : (2 : Int) ∣ eval p x := weaken (k := 1) pos root
      by_cases same : (2 : Int) ∣ x-e
      · exact same
      have alt : (2 : Int) ∣ x-(1-e) := by unfold e at *; omega
      obtain ⟨q, eq⟩ := (Hensel.taylor p (1-e) (x-(1-e))).1
      rw [show 1-e+(x-(1-e)) = x by omega] at eq
      rw [eq] at even
      have a : (2 : Int) ∣ Hensel.slope p (1-e) * (x-(1-e)) := Int.dvd_mul_of_dvd_right alt
      have b : (2 : Int) ∣ (x-(1-e))*(x-(1-e))*q :=
        Int.dvd_mul_of_dvd_left (Int.dvd_mul_of_dvd_left alt)
      have y := Int.dvd_sub (Int.dvd_sub even b) a
      simp only [Int.add_sub_cancel] at y
      exact (h.2.2 (Int.emod_eq_zero_of_dvd y)).elim
    let a := (Hensel.root p e (n+1)).base
    let j : Jump := ⟨a, 1, n+1, by decide, by omega⟩
    intro x k
    change k ≤ (Tree.jump 0 j (.flat 0)).orderAt x ↔ _
    have pay : j.paid = n+1 := Nat.one_mul _
    by_cases le : k ≤ n+1
    · rw [j.shallow _ _ (by rw [pay]; exact le), and_iff_right le]
      have width : j.width k = k := by simp [Jump.width, j]
      rw [width]
      by_cases pos : 0 < k
      · have hit : W (n+1) ∣ eval p a :=
          (unique _ (by omega) a).mp (by simp [Coset.Contains, a])
        have eq := (unique k pos a).mpr (weaken le hit)
        rw [← unique k pos x]
        apply shadow
        change W k ∣ x-a-(x-(Hensel.root p e k).base)
        rw [show x-a-(x-(Hensel.root p e k).base) = -(a-(Hensel.root p e k).base) by omega]
        exact Int.dvd_neg.mpr eq
      · rw [show k = 0 by omega]; simp [W]
    · have bound : (Tree.jump 0 j (.flat 0)).orderAt x ≤ n+1 := by
        rw [Tree.orderAt, pay]
        dsimp only
        split
        · simp [Tree.orderAt]
        · next bad =>
          have nz : x-j.center ≠ 0 := fun z => bad (by rw [z]; simp)
          have small : (x-j.center).trailingZeros < j.depth :=
            Nat.lt_of_not_ge fun d => bad ((tz_iff nz _).mp d)
          simp only [j, Nat.one_mul, Nat.zero_add] at small ⊢
          omega
      omega
  · contradiction

/-! ### 偶数の三次係数を消す
逆順の多項式を偶数の単根から持ち上げる。因子 1−yx は常に奇数。
-/
def foldCubic (n : Nat) (p : Poly) : Poly :=
  match p with
  | [a,b,c,d] =>
    if c%2 = 1 ∧ d%2 = 0 then
      let y := (Hensel.root [d,c,b,a] 0 n).base
      [a,b+y*a,c+y*(b+y*a)]
    else p
  | _ => p

theorem foldCubic_ok (n : Nat) (p : Poly) (x : Int) {k : Nat} (le : k ≤ n) :
    W k ∣ eval (foldCubic n p) x ↔ W k ∣ eval p x := by
  by_cases z : n = 0
  · rw [show k = 0 by omega]; simp [W]
  unfold foldCubic
  split
  · next a b c d =>
    split
    · next h =>
      let r := Hensel.root [d,c,b,a] 0 n
      have seed : Hensel.Good [d,c,b,a] 2 0 1 := by
        constructor <;> simp [eval,Hensel.slope_cons] <;> omega
      have near := (Hensel.root_iff seed (by omega : 0 < n) r.base).mp
        (by change r.Contains r.base; simp [Coset.Contains])
      let y := r.base
      have even : (2 : Int) ∣ y*x := Int.dvd_mul_of_dvd_left (by unfold y; omega)
      let q := [a,b+y*a,c+y*(b+y*a)]
      refine (odd_cancel (by omega : (1-y*x)%2 = 1) k (eval q x)).symm.trans ?_
      symm
      apply shadow
      rw [show eval [a,b,c,d] x - (1-y*x)*eval q x =
        x^3*eval [d,c,b,a] y by simp only [q,eval]; grind]
      exact Int.dvd_mul_of_dvd_right (weaken le near.2)
    · rfl
  · rfl

private def branch (next : Poly → Tree) (p : Poly) : Tree :=
  if EvenCoeffs p.tail then peel next p else
    Tree.join (peel next (affine 0 2 p)) (peel next (affine 1 2 p))
private theorem branch_ok {n : Nat} {next : Poly → Tree}
    (ih : ∀ p, Represents n p (next p)) (p : Poly) : Represents (n+1) p (branch next p) := by
  intro x k
  rw [branch]
  split
  · next h => exact peel_ok ih p h x k
  · rw [Tree.order_join]
    split
    · rw [peel_ok ih _ (tail_affine _ _), eval_affine, show 0 + 2 * (x / 2) = x by omega]
    · rw [peel_ok ih _ (tail_affine _ _), eval_affine, show 1 + 2 * (x / 2) = x by omega]

private theorem branch_height {f : Nat} {next : Poly → Tree} (ok : ∀ p, (next p).height ≤ f)
    (p : Poly) : (branch next p).height ≤ f+1 := by
  have small (q : Poly) : (peel next q).height ≤ f := by
    unfold peel
    split
    · rw [Tree.height_raise]; exact ok _
    · exact Nat.zero_le _
  rw [branch]
  split
  · exact Nat.le_succ_of_le (small _)
  · exact Nat.le_trans (Tree.height_join ..) (Nat.succ_le_succ (Nat.max_le.mpr ⟨small _,small _⟩))

/-- 再帰の引数は残りの精度。共通因子、単根、複数ビットのジャンプ、偶奇分岐の順に試す。 -/
private def grow : Nat → Poly → Tree
  | 0, _ => .flat 0
  | n+1, p =>
    let q := foldCubic (n+1) (trim (reduce (n+1) p))
    let g := content (n+1) q
    if _ : 0 < g then Tree.raiseBy g (grow (n+1-g) (divide g q)) else
    if let some t := simple n q then t else
    match propose (n+1) q with
    | some j => .jump 0 j (grow (n+1-j.paid) (j.inside (n+1) q))
    | none => branch (grow n) q
termination_by n _ => n
decreasing_by
  · exact Nat.sub_lt (Nat.succ_pos n) ‹0 < g›
  · exact Nat.sub_lt (Nat.succ_pos n) (Nat.mul_pos j.hm j.hd)
  · exact Nat.lt_succ_self n

private theorem grow_spec (n : Nat) (p : Poly) :
    Represents n p (grow n p) ∧ (grow n p).height ≤ n := by
  induction n using Nat.strongRecOn generalizing p with
  | ind n ih =>
    cases n with
    | zero =>
      rw [grow]
      refine ⟨?_,Nat.zero_le _⟩
      intro x k; cases k <;> simp [Tree.orderAt,W]
    | succ n =>
      let q := foldCubic (n+1) (trim (reduce (n+1) p))
      suffices Represents (n+1) q (grow (n+1) p) ∧ (grow (n+1) p).height ≤ n+1 by
        refine ⟨?_,this.2⟩
        intro x k
        rw [this.1 x k]
        apply and_congr_right
        intro h
        unfold q
        rw [foldCubic_ok _ _ _ h,eval_trim]
        exact shadow (weaken h (eval_reduce _ _ _))
      rw [grow]; dsimp only
      split
      · next pos =>
        let g := content (n+1) q
        have hg : 0 < g := pos
        have facts := (content_iff (n+1) g q).mp (Nat.le_refl _)
        obtain ⟨rep,ht⟩ := ih (n+1-g) (by omega) (divide g q)
        rw [Tree.height_raise]
        refine ⟨?_,Nat.le_trans ht (Nat.sub_le ..)⟩
        intro x k
        rw [Tree.order_raise,eval_divide facts.2]
        exact Tree.scaled facts.1 (rep x) k
      · split
        · next t ok => exact simple_ok ok
        · split
          · next j e =>
            have cert := propose_spec (n+1) q
            rw [show propose (n+1) q = some j from e] at cert
            have pay : 0 < j.paid := Nat.mul_pos j.hm j.hd
            obtain ⟨rep,ht⟩ := ih (n+1-j.paid) (by omega) (j.inside (n+1) q)
            exact ⟨Fits.inside_ok (j:=j) cert.1 rep,Nat.succ_le_succ (Nat.le_trans ht (by omega))⟩
          · have child := ih n (by omega)
            exact ⟨branch_ok (fun p => (child p).1) q,branch_height (fun p => (child p).2) q⟩

def build (n : Nat) (p : Poly) := grow n (shorten n p)
theorem build_correct (n : Nat) (p : Poly) : Represents n p (build n p) := by
  intro x k
  rw [build,(grow_spec n _).1]
  exact and_congr_right fun h => (shadow (weaken h (shorten_correct n p x))).symm
theorem height_bound (n : Nat) (p : Poly) : (build n p).height ≤ n := (grow_spec n _).2

theorem query_correct {k n : Nat} (le : k ≤ n) (p : Poly) (x : Int) :
    (build n p).query k x = true ↔ W k ∣ eval p x := by
  rw [Tree.query_iff, build_correct, and_iff_right le]
theorem order_bound (n : Nat) (p : Poly) (x : Int) : (build n p).orderAt x ≤ n :=
  ((build_correct n p x _).mp (Nat.le_refl _)).1

/-- 原点をずらしたり刻みを変えたりしても同じ構築器を使える。 -/
theorem query_affine {k n : Nat} (le : k ≤ n) (p : Poly) (a b x : Int) :
    (build n (affine a b p)).query k x = true ↔ W k ∣ eval p (a + b*x) := by
  rw [query_correct le, eval_affine]
theorem nextRoot_correct {k n : Nat} (le : k ≤ n) (p : Poly) (start : Int) :
    First (fun i => W k ∣ eval p (start+i)) (nextRoot ((build n p).classes k) start) := by
  refine (First.select_ok (F := fun c i => c.Contains (start+i)) _
    (fun c _ => c.delay_first start)).congr ?_
  intro i
  rw [Tree.classes_correct, build_correct, and_iff_right le]

theorem first_root {k n : Nat} (le : k ≤ n) (p : Poly) (want : Bool) :
    First (fun i => W k ∣ eval p i ↔ want = true) ((build n p).seek want k) := by
  apply (Tree.seek_correct _ _ _).congr
  intro j
  rw [build_correct, and_iff_right le]
end Dyadic

-- Newton
namespace Dyadic
/-! ## Newton 基底から整数係数へ
C(x,i) と階乗は仕様だけに現れる。実行時は下降階乗基底で分母を払う。
-/
def choose : Nat → Nat → Int
  | _, 0 => 1
  | 0, _+1 => 0
  | x+1, i+1 => choose x i + choose x (i+1)
theorem choose_above {x i : Nat} (lt : x < i) : choose x i = 0 := by
  induction x generalizing i with
  | zero => cases i <;> simp_all [choose]
  | succ x ih =>
    cases i with
    | zero => omega
    | succ i => rw [choose, ih (by omega), ih (by omega), Int.zero_add]
theorem adjacent (x i : Nat) :
    ((x : Int) - i) * choose x i = ((i : Int)+1) * choose x (i+1) := by
  induction x generalizing i with
  | zero => cases i <;> simp [choose]
  | succ x ih =>
    cases i with
    | zero => have h := ih 0; simp [choose] at h ⊢; omega
    | succ i =>
      have h := ih i
      have g := ih (i+1)
      rw [choose, choose]
      simp only [Int.natCast_add, Int.natCast_one] at g ⊢
      grind

def series (x : Nat) : Nat → List Int → Int
  | _, [] => 0
  | i, c :: cs => c * choose x i + series x (i+1) cs
def newton (cs : List Int) (x : Nat) := series x 0 cs

/-- 返り値は共通分母と分子の係数。最後の係数では余分な因子を掛けない。 -/
def clearFrom : Nat → List Int → Nat × Poly
  | _, [] => (1, [])
  | _, [c] => (1, [c])
  | i, c :: b :: cs =>
    let (d, p) := clearFrom (i+1) (b :: cs)
    let m := (i+1)*d
    (m, push (-↑i) 1 (m*c) p)
private theorem cleared (x i : Nat) (cs : List Int) :
    choose x i * eval (clearFrom i cs).2 x = (clearFrom i cs).1 * series x i cs := by
  induction cs generalizing i with
  | nil => simp [clearFrom, eval, series]
  | cons c cs ih =>
    cases cs with
    | nil => simp [clearFrom, eval, series, Int.mul_comm]
    | cons b cs =>
      have h := ih (i+1)
      have a := adjacent x i
      rw [clearFrom, series]
      simp only [eval_push, Int.natCast_mul, Int.natCast_add, Int.natCast_one]
      grind

def fac : Nat → Nat
  | 0 => 1
  | n+1 => (n+1) * fac n
theorem clear_size (i : Nat) (cs : List Int) :
    fac i * (clearFrom i cs).1 = fac (i + (cs.length-1)) ∧
    (clearFrom i cs).2.length = cs.length := by
  induction cs generalizing i with
  | nil => simp [clearFrom]
  | cons c cs ih =>
    cases cs with
    | nil => simp [clearFrom]
    | cons b cs =>
      have h := ih (i+1)
      rw [fac] at h
      rw [clearFrom]
      simp only [List.length_cons, Nat.add_sub_cancel, length_push] at h ⊢
      rw [← Nat.mul_assoc, Nat.mul_comm (fac i), show i + (cs.length+1) = i+1+cs.length by omega]
      exact ⟨h.1, congrArg Nat.succ h.2⟩

def numerator (cs : List Int) : Poly := (clearFrom 0 cs).2
theorem numerator_length (cs : List Int) : (numerator cs).length = cs.length := (clear_size 0 cs).2
theorem numerator_exact (cs : List Int) (x : Nat) :
    eval (numerator cs) x = fac (cs.length-1) * newton cs x := by
  have d := (clear_size 0 cs).1
  simp [fac] at d
  simpa [numerator, newton, choose, d] using cleared x 0 cs

/-- v₂(d!) = ⌊d/2⌋ + ⌊d/4⌋ + …。 -/
def loss (d : Nat) : Nat :=
  if d = 0 then 0 else d/2 + loss (d/2)
termination_by d
decreasing_by omega
theorem loss_le (d : Nat) : loss d ≤ d := by
  induction d using Nat.strongRecOn with
  | ind d ih =>
    rw [loss]
    split
    · omega
    · have := ih (d/2) (by omega); omega
private def oddFactors : Nat → Nat
  | 0 => 1
  | n+1 => (if (n+1)%2 = 0 then 1 else n+1) * oddFactors n
private theorem oddFactors_odd (n : Nat) : oddFactors n % 2 = 1 := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [oddFactors, Nat.mul_mod, ih]
    split
    · decide
    · rw [show (n+1)%2 = 1 by omega]
private theorem factorial_half (n : Nat) : fac n = 2^(n/2) * fac (n/2) * oddFactors n := by
  induction n with
  | zero => decide
  | succ n ih =>
    rw [fac, ih, oddFactors]
    split
    · have next : (n+1)/2 = n/2+1 := by omega
      have twice : n+1 = (n/2+1)*2 := by omega
      rw [next, fac, Nat.pow_succ, Nat.one_mul]
      grind
    · rw [show (n+1)/2 = n/2 by omega]; grind

theorem factorial_odd_part (d : Nat) : ∃ u : Nat, u%2 = 1 ∧ fac d = 2 ^ loss d * u := by
  induction d using Nat.strongRecOn with
  | ind d ih =>
    rw [loss]
    split
    · next h => subst d; exact ⟨1, by decide, by decide⟩
    · obtain ⟨u, hu, e⟩ := ih (d/2) (by omega)
      refine ⟨u * oddFactors d, by rw [Nat.mul_mod, hu, oddFactors_odd], ?_⟩
      rw [factorial_half d, e, Nat.pow_add]
      grind

theorem clear_iff (w d : Nat) (z : Int) : W (loss d + w) ∣ (fac d : Int) * z ↔ W w ∣ z := by
  obtain ⟨u, hu, e⟩ := factorial_odd_part d
  have nz : W (loss d) ≠ 0 := Int.ne_of_gt (Int.pow_pos (by decide : (0 : Int) < 2))
  rw [e, Int.natCast_mul, Int.natCast_pow, Int.mul_assoc, show W (loss d + w) = W (loss d) * W w from Int.pow_add ..]
  exact (Int.mul_dvd_mul_iff_left nz).trans (odd_cancel (by omega) w z)

/-- 分母を払う前に実際に必要な係数だけを残す。 -/
def compact (w : Nat) (cs : List Int) := trim (reduce w cs)
theorem compact_ok (w : Nat) (cs : List Int) (x : Nat) :
    W w ∣ newton (compact w cs) x ↔ W w ∣ newton cs x := by
  have t (ds : List Int) (i : Nat) : series x i (trim ds) = series x i ds := by
    induction ds generalizing i with
    | nil => rfl
    | cons d ds ih =>
      rw [trim, series, ← ih]
      dsimp only
      split
      · next h => rw [h.1, h.2]; simp [series]
      · rfl
  unfold newton compact
  rw [t]
  apply shadow
  generalize 0 = i
  induction cs generalizing i with
  | nil => simp [reduce, series]
  | cons c cs ih =>
    have e := Int.emod_add_mul_ediv c (W w)
    obtain ⟨q,hq⟩ := ih (i+1)
    change W w ∣ c % W w * choose x i + series x (i+1) (reduce w cs) -
      (c * choose x i + series x (i+1) cs)
    exact ⟨q - c / W w * choose x i, by grind⟩

/-- 二項係数の表は対角成分が 1 の下三角行列。最初の非零の位置は不変。 -/
private def firstNZ (w : Nat) : Nat → List Int → Option Nat
  | _, [] => none
  | i, c::cs => if W w ∣ c then firstNZ w (i+1) cs else some i
private theorem firstNZ_ok (w i : Nat) (cs : List Int) :
    First (fun j => ¬W w ∣ series j i cs) (firstNZ w i cs) := by
  have above (ds : List Int) (x d : Nat) (lt : x < d) : series x d ds = 0 := by
    induction ds generalizing d with
    | nil => rfl
    | cons c ds ih => simp [series, choose_above lt, ih (d+1) (by omega)]
  have diag (x : Nat) : choose x x = 1 := by
    induction x with
    | zero => rfl
    | succ x ih => rw [choose, ih, choose_above (show x < x+1 by omega), Int.add_zero]
  induction cs generalizing i with
  | nil => constructor <;> simp [firstNZ, series]
  | cons c cs ih =>
    rw [firstNZ]
    split
    · next h =>
      apply (ih (i+1)).congr
      intro j
      apply not_congr
      symm
      apply shadow
      rw [series, Int.add_sub_cancel]
      exact Int.dvd_mul_of_dvd_left h
    · next miss =>
      constructor
      · intro j e
        cases e
        simpa [series, diag, above cs i (i+1) (by omega)] using miss
      · intro j hj
        refine ⟨i, rfl, Nat.le_of_not_gt (fun lt => hj ?_)⟩
        rw [above _ _ _ lt]
        simp

/-! ### 分母を払い、零点を決めるモニック因子だけを持ち上げる -/
namespace Factor
open Monic

/-- 返すのは d!/i! と、下降階乗基底での係数。両方とも法 m で保つ。 -/
def clear (m : Int) : Nat → Poly → Int × Poly
  | _, [] => (1, [])
  | _, [c] => (1, [c%m])
  | i, c::b::cs =>
    let z := clear m (i+1) (b::cs)
    let t := ((i+1 : Nat) * z.1)%m
    (t, t*c%m :: z.2)

abbrev falling := evalAt (fun i => ↑i)
theorem clear_ok (m x : Int) (i : Nat) (cs : Poly) :
    (clear m i cs).1%m = (↑(clearFrom i cs).1 : Int)%m ∧
    m ∣ falling (clear m i cs).2 i x - eval (clearFrom i cs).2 x := by
  induction cs generalizing i with
  | nil => simp [clear,clearFrom,falling,evalAt,eval]
  | cons c cs ih =>
    cases cs with
    | nil =>
      simp [clear,clearFrom,falling,evalAt,eval]
      exact ⟨-(c/m),by rw [Int.mul_neg];have := Int.emod_add_mul_ediv c m;omega⟩
    | cons b cs =>
      obtain ⟨e,⟨v,h⟩⟩ := ih (i+1)
      let t : Int := ↑(i+1) * ↑(clearFrom (i+1) (b::cs)).1
      have r : (↑(i+1) * (clear m (i+1) (b::cs)).1 : Int)%m = t%m := by
        unfold t; rw [Int.mul_emod, e, ← Int.mul_emod]
      rw [clear,clearFrom]
      simp only [Int.natCast_mul,r,Int.emod_emod]
      refine ⟨rfl, (x-i)*v - t*c/m, ?_⟩
      change t%m*c%m + (x-i)*falling _ _ x - eval (push _ 1 (t*c) _) x = _
      rw [eval_push,Hensel.mul_mod]
      have := Int.emod_add_mul_ediv (t*c) m
      grind only

private theorem strip (n : Nat) (p : Poly) (x : Int) :
    W n ∣ falling p 0 x ↔ W (n-content n p) ∣ falling (divide (content n p) p) 0 x := by
  generalize e : content n p = s
  obtain ⟨_,h⟩ := (content_iff n s p).mp (by omega)
  have eq (i : Nat) : falling p i x = W s * falling (divide s p) i x := by
    clear e
    induction p generalizing i with
    | nil => simp [falling,evalAt,divide]
    | cons a p ih =>
      obtain ⟨ha,hp⟩ := List.forall_mem_cons.mp h
      change a+(x-i)*falling p (i+1) x = W s*(a/W s+(x-i)*falling (divide s p) (i+1) x)
      rw [ih hp,Int.mul_add,Int.mul_ediv_cancel' ha]
      grind only
  rw [eq,factor_shift]

/-- 0, 1 で商が奇数になることと、目標精度で余りが消えることを一走査で検査する。 -/
private def check (q : Monic) (m : Int) : Nat → Poly → Bool × Poly
  | i, [] => (decide (i ≠ 0), [])
  | i, a::p =>
    let t := check q m (i+1) p
    let z := q.step m i a t.2
    (t.1 && decide (i>1 ∨ z.1%2 = (if i=0 then 1 else 0)), z.2)
private theorem check_ok (q : Monic) (m x : Int) (i : Nat) (p : Poly) :
    let z := check q m i p
    z.2.length ≤ q.degree ∧ (z.1 → ∃ u : Int, (if i=0 then u%2=1 else i>1 ∨ (2:Int) ∣ x*u) ∧
      m ∣ falling p i x - (u * eval q.coefficients x + eval z.2 x)) := by
  induction p generalizing i with
  | nil =>
    simp only [check,List.length_nil,Nat.zero_le,true_and,decide_eq_true_eq]
    exact fun h => ⟨0,by simp [h],by simp [falling,evalAt,eval]⟩
  | cons a p ih =>
    let t := check q m (i+1) p
    let z := q.step m i a t.2
    obtain ⟨len,ok⟩ := ih (i+1)
    obtain ⟨sz,⟨v,hv⟩⟩ := q.step_ok m i a x t.2 len
    rw [check]
    refine ⟨Nat.le_trans (Nat.le_of_eq sz) (Nat.min_le_left ..),fun h => ?_⟩
    change (t.1 && decide (i>1 ∨ z.1%2 = (if i=0 then 1 else 0))) = true at h
    obtain ⟨pass,c⟩ := Bool.and_eq_true_iff.mp h
    obtain ⟨u,hu,⟨s,hs⟩⟩ := ok pass
    refine ⟨z.1+(x-i)*u,?_,v+(x-i)*s,?_⟩
    · have hit := of_decide_eq_true c
      cases i with
      | zero =>
        simp at hit hu ⊢
        omega
      | succ i =>
        by_cases r : i = 0
        · subst i; simp at hit ⊢
          by_cases ev : (2:Int) ∣ x
          · exact Int.dvd_mul_of_dvd_left ev
          · have : (2:Int) ∣ (x-1)*u := Int.dvd_mul_of_dvd_left (by omega)
            exact Int.dvd_mul_of_dvd_right (by omega)
        · simp [show i+1>1 by omega]
    · change a+(x-i)*falling p (i+1) x - (_ + eval z.2 x) = _
      change a+(x-i)*eval t.2 x - (eval q.coefficients x*z.1+eval z.2 x) = _ at hv
      change falling p (i+1) x - (_ + eval t.2 x) = _ at hs
      grind only

private def expand : Nat → Poly → Poly
  | _, [] => []
  | i, a::p => push (-↑i) 1 a (expand (i+1) p)
private theorem expansion (i : Nat) (p : Poly) (x : Int) :
    eval (expand i p) x = falling p i x := by
  induction p generalizing i with
  | nil => rfl
  | cons a p ih => rw [expand,eval_push,ih]; unfold falling; rw [evalAt]; grind only
private def plus : Poly → Poly → Poly
  | [], p | p, [] => p
  | a::p, b::r => (a+b)::plus p r
private def times (p : Poly) : Poly → Poly
  | [] => []
  | a::r => plus (p.map (· * a)) (0::times p r)

/-- (X−e) による組立除法。法 2 の下降階乗基底を保つ。 -/
private def linearDiv (e : Int) (p : Poly) : Poly × Int :=
  sweep (fun (qs,r) i a => (r::qs, (a+(e-↑i)*r)%2)) ([],0) p 0

/-- 0 と 1 で消える因子を重複度ぶんだけ取り出す。 -/
private def splitRoots : Nat → Poly → Poly × Poly
  | 0, p => ([],p)
  | b+1, p =>
    let e := p.headD 0
    let (q,r) := linearDiv e p
    if r=0 then
      let (roots,u) := splitRoots b q
      (e::roots,u)
    else ([],p)

/-- 1−Uv = Qr を保ち、一次因子を一つずつ Q に加える。 -/
private def seed (p : Poly) : Monic × Poly :=
  let (xs,u) := splitRoots (topOdd p - 1) (reduce 1 p)
  let (q,v,_) := (xs.foldl (fun (q,v,r) e =>
    let c := (linearDiv e r).2
    let err := if c=0 then r else plus r u
    (⟨reduce 1 (q.timesLinear e).lower⟩,
      if c=0 then v else reduce 1 (plus v q.coefficients),
      (linearDiv e err).1)) (⟨[]⟩,[],[1]) : Monic × Poly × Poly)
  (q,v)
private theorem seed_le (p : Poly) : (seed p).1.degree ≤ topOdd p - 1 := by
  have len (n : Nat) (a : Poly) : (splitRoots n a).1.length ≤ n := by
    induction n generalizing a with
    | zero => simp [splitRoots]
    | succ n ih =>
      rw [splitRoots]; dsimp only; split
      · exact Nat.succ_le_succ (ih _)
      · simp
  unfold seed; dsimp only
  refine Nat.le_trans ?_ (len _ (reduce 1 p))
  generalize (splitRoots _ _).1 = xs
  let init : Monic × Poly × Poly := (⟨[]⟩,[],[1])
  conv => rhs; rw [← Nat.zero_add xs.length]
  change _ ≤ init.1.degree + xs.length
  unfold init
  generalize ((⟨[]⟩,[],[1]) : Monic × Poly × Poly) = z
  induction xs generalizing z with
  | nil => exact Nat.le_refl _
  | cons e xs ih =>
    rw [List.foldl_cons,List.length_cons]
    apply Nat.le_trans (ih _)
    dsimp only [Monic.degree,reduce]
    rw [List.length_map,← Monic.degree,timesLinear_degree]
    unfold Monic.degree; omega

private structure LiftState where
  bits : Nat
  factor : Monic
  inverse : Poly

/-- k ビットから t ビットへ進める。逆元は補正分 σ = t−k ビットだけあればよい。 -/
private def liftRound (inputs : List (Int × Nat)) (state : LiftState) (t : Nat) : LiftState :=
  let ⟨k,q,v⟩ := state
  let σ := t-k
  let (u,r) := q.squarePassLow t inputs
  let mul := fun x y => q.remainder (W σ) (fun _ => 0) (times x y)
  let inv := if σ ≤ max 1 (k/2) then v else mul v (plus [2] ((mul u v).map (-·)))
  let delta := mul (divide k r) inv
  ⟨t,⟨plus q.lower (delta.map (W k * ·))⟩,inv⟩

private theorem round_degree (xs : List (Int × Nat)) (z : LiftState) (t : Nat) :
    (liftRound xs z t).factor.degree = z.factor.degree := by
  have add (a b : Poly) : (plus a b).length = max a.length b.length := by
    induction a generalizing b with
    | nil => simp [plus]
    | cons c a ih => cases b <;> simp [plus,ih] <;> omega
  dsimp only [liftRound,Monic.degree]
  rw [add,List.length_map]
  exact Nat.max_eq_left (Monic.remainder_exact ..).1

/-- 係数は一度だけ降順に並べる。次数 0 では持ち上げ不要。 -/
def lift (p : Poly) (n : Nat) : Monic × Poly :=
  let (q,v) := seed p
  if q.degree = 0 then (q,v) else
  let z := (schedule 1 n).foldl (liftRound p.zipIdx.reverse) ⟨1,q,v⟩
  (z.factor,z.inverse)
theorem lift_length (p : Poly) (n : Nat) : (lift p n).1.degree ≤ topOdd p - 1 := by
  unfold lift; dsimp only; split
  · exact seed_le p
  apply List.foldlRecOn (motive:=fun z : LiftState => z.factor.degree ≤ topOdd p - 1)
  · exact seed_le p
  · intro z le t _; rwa [round_degree]

def valid (n : Nat) (p : Poly) (q : Monic) : Bool :=
  let t := check q (W n) 0 p
  t.1 && t.2.all (· == 0)
def factor (n : Nat) (p : Poly) : Poly :=
  if n = 0 then [] else
  let q := (lift p n).1
  if valid n p q then q.coefficients else expand 0 p
theorem factor_ok (n : Nat) (p : Poly) (x : Int) :
    W n ∣ eval (factor n p) x ↔ W n ∣ falling p 0 x := by
  unfold factor
  split
  · next e => simp [e,W]
  · dsimp only
    split
    · next ok =>
      let q := (lift p n).1
      obtain ⟨a,b⟩ := Bool.and_eq_true_iff.mp ok
      obtain ⟨u,odd,eq⟩ := (check_ok q (W n) x 0 p).2 a
      have zero : eval (check q (W n) 0 p).2 x = 0 := by
        suffices ∀ r : Poly, r.all (· == 0) → eval r x = 0 from this _ b
        intro r
        induction r <;> simp_all [eval]
      rw [zero,Int.add_zero] at eq
      exact ((shadow eq).trans (odd_cancel (by simpa using odd : u%2=1) _ _)).symm
    · rw [expansion]

def prepare (w : Nat) (cs : Poly) : Nat × Poly :=
  let n := loss (cs.length-1)+w
  let p := (clear (W n) 0 cs).2
  let g := content n p
  (n-g,divide g p)
theorem prepare_ok (w : Nat) (cs : Poly) (j : Nat) :
    let (n,p) := prepare w cs
    W n ∣ eval (factor n p) j ↔ W w ∣ newton cs j := by
  simp only [prepare,factor_ok,← strip]
  rw [shadow (clear_ok _ _ 0 cs).2]
  change W _ ∣ eval (numerator cs) j ↔ _
  rw [numerator_exact,clear_iff]
end Factor

/-- 既に compact 済みの係数で零を探す。任意の入力には solve を使う。 -/
def solveZero (w : Nat) (cs : List Int) : Option Nat :=
  let (n,p) := Factor.prepare w cs
  (build n (Factor.factor n p)).seek true n
def solve (w : Nat) (want : Bool) (cs : List Int) : Option Nat :=
  if want then solveZero w (compact w cs) else firstNZ w 0 cs
theorem solve_correct (w : Nat) (want : Bool) (cs : List Int) :
    First (fun j => W w ∣ newton cs j ↔ want = true) (solve w want cs) := by
  cases want with
  | false => simpa [solve, newton] using firstNZ_ok w 0 cs
  | true =>
    let z := Factor.prepare w (compact w cs)
    apply (first_root (Nat.le_refl z.1) (Factor.factor z.1 z.2) true).congr
    exact fun j => iff_congr ((Factor.prepare_ok w (compact w cs) j).trans (compact_ok w cs j)) Iff.rfl
end Dyadic

-- Phases
namespace Dyadic
/-! ## 差分表
先頭 n 個のサンプルから各段の先頭を取る。表の全段は保存しない。
先頭 n 個の観測は、それ以後の差分が消えるという仮定なしで復元できる。
-/
def delta (f : Nat → Int) (j : Nat) := f (j+1) - f j
def diff : Nat → (Nat → Int) → Nat → Int
  | 0, f => f
  | n+1, f => diff n (delta f)
def Vanishes (w n : Nat) (f : Nat → Int) : Prop := ∀ j, W w ∣ diff n f j
def triangle : Nat → List Int → List Int
  | 0, _ => []
  | _+1, [] => []
  | n+1, a :: row => a :: triangle n (List.zipWith (· - ·) row (a :: row))
def coeffs (n : Nat) (f : Nat → Int) := triangle n ((List.range n).map f)
theorem coeffs_succ (n : Nat) (f : Nat → Int) : coeffs (n+1) f = f 0 :: coeffs n (delta f) := by
  have e : ((List.range (n+1)).map f).tail = (List.range n).map (fun i => f (i+1)) := by
    simp [List.range_succ_eq_map, Function.comp_def]
  have z : List.zipWith (· - ·) ((List.range (n+1)).map f).tail
      ((List.range (n+1)).map f) = (List.range n).map (delta f) := by
    rw [e]
    apply List.ext_getElem
    · simp
    · intros; simp [delta]
  unfold coeffs
  rw [List.range_succ_eq_map, List.map_cons] at z ⊢
  rw [List.tail_cons] at z
  rw [triangle, z]

theorem coeffs_length (n : Nat) (f : Nat → Int) : (coeffs n f).length = n := by
  induction n generalizing f with
  | zero => rfl
  | succ n ih => rw [coeffs_succ, List.length_cons, ih]
theorem coeff_at (f : Nat → Int) (n i : Nat) (lt : i < (coeffs n f).length) :
    (coeffs n f)[i] = diff i f 0 := by
  induction n generalizing f i with
  | zero => simp [coeffs_length] at lt
  | succ n ih =>
    revert lt
    rw [coeffs_succ]
    intro lt
    cases i with
    | zero => rfl
    | succ i => exact ih (delta f) i (by simpa using lt)
private theorem series_zero (cs : List Int) (i : Nat) : series 0 (i+1) cs = 0 := by
  induction cs generalizing i <;> simp_all [series, choose]
private theorem series_step (cs : List Int) (x i : Nat) :
    series (x+1) (i+1) cs = series x (i+1) cs + series x i cs := by
  induction cs generalizing i with
  | nil => simp [series]
  | cons c cs ih =>
    rw [series, choose, ih]
    simp only [series]
    grind

theorem newton_step (a : Int) (cs : List Int) (x : Nat) :
    newton (a :: cs) (x+1) = newton (a :: cs) x + newton cs x := by
  simp [newton, series, choose, series_step, Int.add_assoc]

/-- 範囲内の補間と、差分が消える場合の外挿を同じ帰納法で示す。 -/
theorem interpolate (w n : Nat) (f : Nat → Int) (x : Nat) (ok : x < n ∨ Vanishes w n f) :
    W w ∣ newton (coeffs n f) x - f x := by
  induction n generalizing f x with
  | zero =>
    have h : W w ∣ f x := ok.resolve_left (by omega) x
    change W w ∣ 0 - f x
    simpa using Int.dvd_neg.mpr h
  | succ n ih =>
    rw [coeffs_succ]
    induction x with
    | zero => simp [newton, series, series_zero, choose]
    | succ x prev =>
      have a := prev (ok.imp_left (by omega))
      have b := ih (delta f) x (ok.imp_left (by omega))
      rw [newton_step]
      rw [delta] at b
      obtain ⟨q, hq⟩ := Int.dvd_add a b
      refine ⟨q, ?_⟩
      omega

theorem funded_newton {w n B j : Nat} {f : Nat → Int} (h : Vanishes w n f) (lt : j < B) :
    W w ∣ newton (coeffs (min n B) f) j ↔ W w ∣ f j := by
  apply shadow
  apply interpolate
  by_cases e : n ≤ B
  · exact .inr (by rwa [Nat.min_eq_left e])
  · exact .inl (by omega)

/-! ### すべて零の段で止める
各段を法 2^w に戻す。打ち切った結果は、完全な差分表の先頭列から
末尾の零を消したものに等しい。
-/
private def shortRows (w : Nat) : Nat → List Int → List Int
  | 0, _ | _, [] => []
  | n+1, a :: row =>
    if a = 0 ∧ row.all (· == 0) then [] else
    a :: shortRows w n (List.zipWith (fun x y => (x-y) % W w) row (a::row))
def compactCoeffs (w n : Nat) (f : Nat → Int) :=
  shortRows w n ((List.range n).map (fun j => f j % W w))
private theorem prefix_delta {w n : Nat} {f : Nat → Int}
    (zero : ∀ i, i < n+1 → W w ∣ f i) (j : Nat) (lt : j < n) : W w ∣ delta f j :=
  Int.dvd_sub (zero _ (by omega)) (zero _ (by omega))
private theorem compact_step (w n : Nat) (f : Nat → Int) :
    compactCoeffs w (n+1) f =
      if (∀ j ∈ List.range (n+1), W w ∣ f j) then []
      else f 0 % W w :: compactCoeffs w n (delta f) := by
  let r := (List.range (n+1)).map (fun j => f j % W w)
  have z : List.zipWith (fun x y => (x-y) % W w) r.tail r =
      (List.range n).map (fun j => delta f j % W w) := by
    apply List.ext_getElem
    · simp [r]
    · intros; simp [r, delta, Int.emod_sub_emod, Int.sub_emod_emod]
  unfold compactCoeffs
  unfold r at z
  rw [List.range_succ_eq_map, List.map_cons] at z ⊢
  rw [List.tail_cons] at z
  rw [shortRows, z]
  simp [Int.dvd_iff_emod_eq_zero]

theorem compactCoeffs_eq (w n : Nat) (f : Nat → Int) :
    compactCoeffs w n f = trim (reduce w (coeffs n f)) := by
  have empty (m : Nat) (g : Nat → Int) :
      compactCoeffs w m g = [] ↔ ∀ i, i < m → W w ∣ g i := by
    cases m with
    | zero => simp [compactCoeffs, shortRows]
    | succ m => simp [compact_step]
  induction n generalizing f with
  | zero => rfl
  | succ n ih =>
    have cons (a : Int) (xs : List Int) : reduce w (a :: xs) = a % W w :: reduce w xs := rfl
    rw [compact_step, coeffs_succ, cons, trim]
    dsimp only
    simp only [← ih]
    split
    · next h =>
      have all : ∀ i, i < n+1 → W w ∣ f i := by simpa using h
      rw [ite_eq_left ⟨Int.emod_eq_zero_of_dvd (all 0 (by omega)), (empty ..).mpr (prefix_delta all)⟩]
    · next h =>
      rw [ite_eq_right]
      rintro ⟨base, tail⟩
      have d := (empty ..).mp tail
      apply h
      intro j hj
      have lt := List.mem_range.mp hj
      clear hj
      induction j with
      | zero => exact Int.dvd_iff_emod_eq_zero.mpr base
      | succ j prev =>
        have := Int.dvd_add (d j (by omega)) (prev (by omega))
        simpa [delta] using this

/-! ## 有限予算と位相
短い予算と非零探索では先頭を直接読む。零の外挿にだけ差分表と木を使う。
どちらも「予算未満で最初」という同じ仕様を満たす。
-/
def scanFrom (test : Nat → Bool) : Nat → Nat → Option Nat
  | _, 0 => none
  | j, n+1 => if test j then some j else scanFrom test (j+1) n
theorem scan_correct (test : Nat → Bool) (j n : Nat) :
    First (fun i => j ≤ i ∧ i < j+n ∧ test i = true) (scanFrom test j n) := by
  induction n generalizing j with
  | zero => constructor <;> simp [scanFrom] <;> omega
  | succ n ih =>
    rw [scanFrom]
    split
    · next h => constructor <;> grind
    · next h =>
      apply (ih (j+1)).congr
      intro i
      grind

def Hit (w : Nat) (want : Bool) (f : Nat → Int) (j : Nat) : Prop := W w ∣ f j ↔ want = true
def direct (w : Nat) (want : Bool) (B : Nat) (f : Nat → Int) : Option Nat :=
  scanFrom (fun j => decide (W w ∣ f j) == want) 0 B
theorem direct_correct (w : Nat) (want : Bool) (B : Nat) (f : Nat → Int) :
    First (fun j => j < B ∧ Hit w want f j) (direct w want B f) := by
  apply (scan_correct _ _ _).congr
  intro i
  cases want <;> simp [Hit]

/-- 先頭 n 項がすべて零なら全体が零になる列では、非零探索は n 項で十分。 -/
theorem nonzero_prefix {w n : Nat} {f : Nat → Int}
    (extend : (∀ j, j < n → W w ∣ f j) → ∀ j, W w ∣ f j) (B : Nat) :
    direct w false (min n B) f = direct w false B f := by
  have d := direct_correct w false B f
  have small (i : Nat) (e : direct w false B f = some i) : i < n := by
    by_cases hi : i < n
    · exact hi
    have pre := d.quiet.2
    rw [e] at pre
    have z := extend (by
      intro j hj
      have no := pre j (show j < i by omega)
      simpa [Hit] using no)
    exact (Bool.false_ne_true ((d.sound i e).2.mp (z i))).elim
  apply First.unique (direct_correct ..)
  constructor
  · intro i e
    exact ⟨Nat.lt_min.mpr ⟨small _ e, (d.sound _ e).1⟩, (d.sound _ e).2⟩
  · intro i hi
    exact d.least i ⟨(Nat.lt_min.mp hi.1).2, hi.2⟩

theorem vanishing_prefix {w n : Nat} {f : Nat → Int} (v : Vanishes w n f)
    (zero : ∀ j, j < n → W w ∣ f j) (j : Nat) : W w ∣ f j := by
  induction n generalizing f j with
  | zero => exact v j
  | succ n ih =>
    have d := ih (f := delta f) v (prefix_delta zero)
    induction j with
    | zero => exact zero 0 (by omega)
    | succ j prev => simpa [delta] using Int.dvd_add (d j) prev

def localFirst (w : Nat) (want : Bool) (n B : Nat) (f : Nat → Int) : Option Nat :=
  if B ≤ n ∨ want = false then direct w want (min n B) f
  else clip B (solveZero w (compactCoeffs w n f))
theorem local_correct {w n B : Nat} {f : Nat → Int} (want : Bool)
    (ok : B ≤ n ∨ Vanishes w n f) :
    First (fun j => j < B ∧ Hit w want f j) (localFirst w want n B f) := by
  rw [localFirst]
  by_cases short : B ≤ n
  · rw [ite_eq_left (.inl short), Nat.min_eq_right short]
    exact direct_correct ..
  have v := ok.resolve_left short
  cases want with
  | false =>
    rw [ite_eq_left (.inr rfl), nonzero_prefix (vanishing_prefix v)]
    exact direct_correct ..
  | true =>
    rw [ite_eq_right (by simp [short]), compactCoeffs_eq]
    apply ((solve_correct w true (coeffs n f)).bounded B).congr
    intro j
    unfold Hit
    rw [shadow (interpolate w n f j (.inr v))]

def horizon (B s r : Nat) : Nat :=
  if r < s then B / s + (if r < B % s then 1 else 0) else 0
theorem rank_lt_iff {s i j r t : Nat} (hr : r < s) (ht : t < s) :
    i*s + r < j*s + t ↔ i < j ∨ i = j ∧ r < t := by
  have across (a b p q : Nat) (h : a < b) (hp : p < s) : a*s+p < b*s+q := by
    have h' := Nat.mul_le_mul_right s (Nat.succ_le_of_lt h)
    rw [Nat.succ_mul] at h'
    omega
  by_cases lt : i < j
  · exact iff_of_true (across i j r t lt hr) (.inl lt)
  by_cases eq : i = j
  · subst i; omega
  have := across j i t r (by omega) ht
  omega

theorem horizon_exact {B s r j : Nat} (hr : r < s) : j < horizon B s r ↔ j*s+r < B := by
  have pos : 0 < s := by omega
  have order := rank_lt_iff (i := j) (j := B/s) hr (Nat.mod_lt B pos)
  rw [Nat.mul_comm (B/s), Nat.add_comm (s * _), Nat.mod_add_div] at order
  rw [order, horizon, ite_eq_left hr]
  split <;> omega
def phase (f : Nat → Int) (s r j : Nat) := f (j*s+r)

/-- 位相ごとの半開区間で最初の解を求め、元の時刻 j*s+r に戻して最小値を選ぶ。 -/
def mergePhases (s B : Nat) (seek : Nat → Nat → Option Nat) :=
  select (fun r => (seek r (horizon B s r)).map (fun j => j*s+r)) (List.range (min s B))
/-- n は係数の個数。s は正の刻み。外挿には Admitted w n s f が必要。 -/
def search (w : Nat) (want : Bool) (n s B : Nat) (f : Nat → Int) : Option Nat :=
  mergePhases s B fun r b => localFirst w want n b (phase f s r)
def Admitted (w n s : Nat) (f : Nat → Int) : Prop := ∀ r, r < s → Vanishes w n (phase f s r)
theorem search_correct {w n s : Nat} {f : Nat → Int} (pos : 0 < s)
    (ok : Admitted w n s f) (want : Bool) (B : Nat) :
    First (fun k => k < B ∧ Hit w want f k) (search w want n s B f) := by
  let F := fun r k => ∃ j, k = j*s+r ∧ j < horizon B s r ∧ Hit w want (phase f s r) j
  unfold search mergePhases
  refine (First.select_ok (F := F) _ ?_).congr ?_
  · intro r hr
    have lt := (Nat.lt_min.mp (List.mem_range.mp hr)).1
    exact (local_correct want (.inr (ok r lt))).map _ (fun i j h =>
      Nat.add_le_add_right (Nat.mul_le_mul_right s h) r)
  · intro k
    constructor
    · rintro ⟨r, hr, j, rfl, hj, hit⟩
      have lt := (Nat.lt_min.mp (List.mem_range.mp hr)).1
      exact ⟨(horizon_exact lt).mp hj, hit⟩
    · rintro ⟨hk, hit⟩
      have hr := Nat.mod_lt k pos
      have small := Nat.mod_le k s
      have e : k / s * s + k % s = k := by
        rw [Nat.mul_comm, Nat.add_comm, Nat.mod_add_div]
      refine ⟨k%s, List.mem_range.mpr (by omega), k/s, e.symm, ?_, ?_⟩
      · exact (horizon_exact hr).mpr (by omega)
      · change Hit w want f (k/s*s+k%s)
        rwa [e]

theorem search_eq_direct {w n s : Nat} {f : Nat → Int} (pos : 0 < s)
    (ok : Admitted w n s f) (want : Bool) (B : Nat) : search w want n s B f = direct w want B f :=
  (search_correct pos ok want B).unique (direct_correct ..)

/-- 係数または直接読むサンプルの個数。早期終了前の上限を数える。 -/
def count (B s n r : Nat) := min n (horizon B s r)
private theorem count_horizon {B s n r : Nat} (hr : r < s) :
    count B s n r = horizon (min B (n*s)) s r := by
  have e (j : Nat) : j < count B s n r ↔ j < horizon (min B (n*s)) s r := by
    rw [count, Nat.lt_min, horizon_exact hr, horizon_exact hr, Nat.lt_min]
    have h := rank_lt_iff (i := j) (j := n) hr (show 0 < s by omega)
    simp at h
    rw [h, and_comm]
  exact Nat.le_antisymm (by have := e (horizon (min B (n*s)) s r); omega)
    (by have := e (count B s n r); omega)
private theorem sum_horizon (B s m : Nat) (h : m ≤ s) :
    ((List.range m).map (horizon B s)).sum = m * (B/s) + min m (B%s) := by
  induction m with
  | zero => simp
  | succ m ih =>
    rw [List.range_succ, List.map_append, List.sum_append, ih (by omega), Nat.succ_mul]
    simp only [List.map_cons, List.map_nil, List.sum_cons, List.sum_nil, Nat.add_zero,
      horizon, ite_eq_left (show m < s by omega)]
    split <;> omega

theorem coefficientTotal_exact (B s n : Nat) (pos : 0 < s) :
    ((List.range s).map (count B s n)).sum = min B (n*s) := by
  have e : (List.range s).map (count B s n) =
      (List.range s).map (horizon (min B (n*s)) s) :=
    List.map_congr_left fun _ h => count_horizon (List.mem_range.mp h)
  rw [e, sum_horizon _ _ _ (Nat.le_refl _),
    Nat.min_eq_right (Nat.le_of_lt (Nat.mod_lt _ pos)), Nat.add_comm, Nat.mod_add_div]
end Dyadic

-- Linear
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]
/-! ## 観測列が有限差分で表せる条件
M は観測が生成する加群。自由加群や基底は仮定しない。
Generated は内部の証明に使う。有限語ベクトルでは座標数から導出する。
-/

private def Odd (z : Int) : Prop := ∃ u : Int, z = 1 + 2*u

structure Linear (M : Type u) [IntModule M] where
  apply : M → M
  onZero : apply 0 = 0
  onAdd : ∀ x y, apply (x+y) = apply x+apply y
  onScale : ∀ (z : Int) x, apply (z • x) = z • apply x
instance : CoeFun (Linear M) (fun _ => M → M) := ⟨Linear.apply⟩
theorem lin_ext {A B : Linear M} (eq : ∀ x, A x = B x) : A = B := by
  cases A; cases B; simp_all [funext_iff]
def comp (f g : Linear M) : Linear M where
  apply x := f (g x)
  onZero := (congrArg f.apply g.onZero).trans f.onZero
  onAdd x y := (congrArg f.apply (g.onAdd x y)).trans (f.onAdd _ _)
  onScale k x := (congrArg f.apply (g.onScale k x)).trans (f.onScale _ _)

def power (f : Linear M) : Nat → Linear M
  | 0 => ⟨id, rfl, fun _ _ => rfl, fun _ _ => rfl⟩
  | n+1 => comp f (power f n)
theorem power_add (f : Linear M) (a b : Nat) (x : M) :
    power f (a+b) x = power f a (power f b x) := by
  induction a with
  | zero => simp only [Nat.zero_add]; rfl
  | succ a ih =>
    rw [Nat.succ_add]
    change f (power f (a+b) x) = f (power f a (power f b x))
    rw [ih]

def sumM (v : Nat → M) : Nat → M
  | 0 => 0
  | n+1 => sumM v n+v n
theorem sumM_closed {P : M → Prop} (zero : P 0)
    (add : ∀ {a b}, P a → P b → P (a+b)) (v : Nat → M) (n : Nat)
    (each : ∀ i, i < n → P (v i)) : P (sumM v n) := by
  induction n with
  | zero => exact zero
  | succ n ih => exact add (ih fun i hi => each i (by omega)) (each n (by omega))
theorem sumM_congr {v z : Nat → M} (n : Nat) (h : ∀ i, i < n → v i = z i) :
    sumM v n = sumM z n := by
  induction n with
  | zero => rfl
  | succ n ih => rw [sumM, sumM, ih (fun i hi => h i (by omega)), h n (by omega)]
theorem power_sum_map (f : Linear M) (v : Nat → M) (n : Nat) :
    f (sumM v n) = sumM (fun i => f (v i)) n := by
  induction n with
  | zero => exact f.onZero
  | succ n ih => rw [sumM, sumM, f.onAdd, ih]
def Recurrence (n : Nat) (c : Nat → Int) (v : Nat → M) : Prop :=
  ∀ k, v (k+n) = sumM (fun i => c i • v (k+i)) n
theorem recurrence_closed {n c} {v : Nat → M} (r : Recurrence n c v)
    {P : M → Prop} (zero : P 0)
    (add : ∀ {a b}, P a → P b → P (a+b))
    (scalar : ∀ (q : Int) {a : M}, P a → P (q • a))
    (first : ∀ i, i < n → P (v i)) (k : Nat) : P (v k) := by
  induction k using Nat.strongRecOn with
  | ind k ih =>
    by_cases small : k < n
    · exact first k small
    have h : k-n+n = k := by omega
    rw [← h, r (k-n)]
    apply sumM_closed zero add
    intro i it
    apply scalar
    exact ih (k-n+i) (by omega)

theorem recurrence_zero {n c} {v : Nat → M} (r : Recurrence n c v)
    (first : ∀ i, i < n → v i = 0) : ∀ k, v k = 0 := by
  apply recurrence_closed (P := fun x : M => x = 0) r rfl ?_ ?_ first
  · rintro _ _ rfl rfl; exact AddCommMonoid.add_zero _
  · rintro k _ rfl; exact IntModule.zsmul_zero k

def FirstNonzero (v : Nat → M) (B k : Nat) : Prop := k < B ∧ v k≠0 ∧ ∀ i, i < k → v i = 0
theorem first_nonzero_prefix {n c} {v : Nat → M} (r : Recurrence n c v) (B k : Nat) :
    FirstNonzero v B k ↔ FirstNonzero v (min n B) k := by
  constructor
  · rintro ⟨h, hit, earlierZero⟩
    have small : k < n := by
      by_cases early : k < n
      · exact early
      have all := recurrence_zero r (fun i hi => earlierZero i (by omega))
      exact (hit (all k)).elim
    exact ⟨by omega, hit, earlierZero⟩
  · rintro ⟨h, hit, earlierZero⟩
    exact ⟨by omega, hit, earlierZero⟩

def Generated (D : Linear M) (h : M) (n : Nat) : Prop :=
  ∀ x, ∃ c : Nat → Int, x = sumM (fun i => c i • power D i h) n
theorem recurrence_of_generated {D : Linear M} {h : M} {n : Nat} (g : Generated D h n) :
    ∃ c, Recurrence n c (fun i => power D i h) := by
  obtain ⟨c, hc⟩ := g (power D n h)
  refine ⟨c, fun k => ?_⟩
  change power D (k+n) h = sumM (fun i => c i • power D (k+i) h) n
  rw [power_add, hc, power_sum_map]
  apply sumM_congr
  intro i _
  rw [(power D k).onScale, power_add D k i]

/-- 加群内で a の倍数となることを、商を作らずに記述する。 -/
def Layer (a : Int) (x : M) : Prop := ∃ y : M, x = a • y
theorem layer_zero (a : Int) : Layer a (0:M) := ⟨0, (IntModule.zsmul_zero a).symm⟩
theorem layer_add {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x+y) := by
  obtain ⟨u, hu⟩ := hx
  obtain ⟨v, hv⟩ := hy
  exact ⟨u+v, by rw [hu, hv, IntModule.zsmul_add]⟩
private theorem layer_sub {a : Int} {x y : M} (hx : Layer a x) (hy : Layer a y) : Layer a (x-y) := by
  obtain ⟨u, hu⟩ := hx
  obtain ⟨v, hv⟩ := hy
  exact ⟨u-v, by rw [hu, hv, IntModule.zsmul_sub]⟩
theorem layer_scale {a : Int} (b : Int) {x : M} (hx : Layer a x) : Layer a (b • x) := by
  obtain ⟨u, eq⟩ := hx
  refine ⟨b • u, ?_⟩
  rw [eq, ← IntModule.mul_zsmul, ← IntModule.mul_zsmul, Int.mul_comm a b]
private theorem even_smul_of_not_odd {a : Int} (na : ¬ Odd a) (x : M) : Layer 2 (a • x) := by
  have mod := Int.emod_add_mul_ediv a 2
  by_cases odd : a%2 = 1
  · exact (na ⟨a/2, by omega⟩).elim
  have e : a = 2*(a/2) := by omega
  exact ⟨(a/2) • x, by rw [← IntModule.mul_zsmul, ← e]⟩
private theorem odd_term_even {a : Int} (odd : Odd a) {x : M}
    (hx : Layer 2 (a • x)) : Layer 2 x := by
  obtain ⟨k, e⟩ := odd
  have y : Layer 2 ((2*k) • x) := ⟨k • x, IntModule.mul_zsmul 2 k x⟩
  have difference := layer_sub hx y
  rw [e, IntModule.add_zsmul, IntModule.one_zsmul] at difference
  rwa [show x+(2*k) • x-(2*k) • x = x by grind] at difference
private theorem sumM_except {v : Nat → M} (n j : Nat) (inside : j < n)
    (h : ∀ i, i < n → i≠j → Layer 2 (v i)) : Layer 2 (sumM v n-v j) := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases last : j = n
    · subst j
      rw [sumM, show sumM v n+v n-v n = sumM v n by grind]
      exact sumM_closed (layer_zero 2) layer_add v n (fun i hi => h i (by omega) (by omega))
    · rw [sumM, show sumM v n+v n-v j = (sumM v n-v j)+v n by grind]
      exact layer_add (ih (by omega) (fun i hi ne => h i (by omega) ne)) (h n (by omega) (by omega))
private theorem least_bounded {P : Nat → Prop} (n : Nat)
    (some : ∃ i, i < n ∧ P i) : ∃ j, j < n ∧ P j ∧ ∀ i, i < j → ¬ P i := by
  induction n with
  | zero => obtain ⟨i, bad, _⟩ := some; omega
  | succ n ih =>
    by_cases earlier : ∃ i, i < n ∧ P i
    · obtain ⟨j, jl, h, before⟩ := ih earlier
      exact ⟨j, by omega, h, before⟩
    · obtain ⟨i, il, ip⟩ := some
      have atEnd : i = n := by
        by_cases low : i < n
        · exact (earlier ⟨i, low, ip⟩).elim
        · omega
      exact ⟨i, il, ip, fun j hj h => earlier ⟨j, by omega, h⟩⟩

private theorem backward_from_tail {P : Nat → Prop} (d : Nat)
    (tail : ∀ i, d ≤ i → P i) (step : ∀ i, (∀ j, i < j → P j) → P i) : ∀ i, P i := by
  induction d with
  | zero => exact fun i => tail i (Nat.zero_le _)
  | succ d ih =>
    apply ih
    intro i hi
    by_cases same : i = d
    · subst i
      exact step d (fun j hj => tail j (by omega))
    · exact tail i (by omega)

-- 最初の奇係数から逆向きに偶数性を伝播させる。
private theorem recurrence_even_from_tail {n c} {v : Nat → M} (rec : Recurrence n c v)
    (d : Nat) (tail : ∀ i, d ≤ i → Layer 2 (v i)) : ∀ i, n ≤ i → Layer 2 (v i) := by
  by_cases ex : ∃ j, j < n ∧ Odd (c j)
  · obtain ⟨j, jn, odd, earlier⟩ := least_bounded n ex
    have all := backward_from_tail (P := fun i => j ≤ i → Layer 2 (v i)) d
      (fun i hi _ => tail i hi) (by
        intro i future ji
        let b := i-j
        let f := fun s => c s • v (b+s)
        have vlater : Layer 2 (v (b+n)) := future (b+n) (by dsimp [b]; omega) (by dsimp [b]; omega)
        have eq := rec b
        change v (b+n) = sumM f n at eq
        rw [eq] at vlater
        have others : Layer 2 (sumM f n-f j) := sumM_except n j jn (by
          intro l _ ne
          by_cases low : l < j
          · exact even_smul_of_not_odd (earlier l low) _
          · exact layer_scale (c l)
              (future (b+l) (by dsimp [b]; omega) (by dsimp [b]; omega)))
        have last := layer_sub vlater others
        rw [show sumM f n-(sumM f n-f j) = f j by grind] at last
        change Layer 2 (c j • v (b+j)) at last
        rw [show b+j = i by dsimp [b]; omega] at last
        exact odd_term_even odd last)
    exact fun i hi => all i (by omega)
  · intro i hi
    have e : i-n+n = i := by omega
    rw [← e, rec (i-n)]
    apply sumM_closed (layer_zero 2) layer_add
    intro j jn
    exact even_smul_of_not_odd (fun od => ex ⟨j, jn, od⟩) _

private theorem positive_power_zero {D : Linear M} {h : M} {d : Nat}
    (dead : power D d h = 0) {k : Nat} (le : d ≤ k) : power D k h = 0 := by
  obtain ⟨i, rfl⟩ := Nat.le.dest le
  rw [Nat.add_comm d i, power_add, dead, (power D i).onZero]
theorem finite_to_internal_halving {D : Linear M} {h : M} {n : Nat}
    (gen : Generated D h n) (finite : ∃ d, power D d h = 0) : ∀ x, Layer 2 (power D n x) := by
  obtain ⟨d, dead⟩ := finite
  obtain ⟨c, r⟩ := recurrence_of_generated gen
  have even := recurrence_even_from_tail r d
    (fun i hi => by rw [positive_power_zero dead hi]; exact layer_zero 2)
  intro x
  obtain ⟨co, eq⟩ := gen x
  rw [eq, power_sum_map]
  apply sumM_closed (layer_zero 2) layer_add
  intro j _
  rw [(power D n).onScale, ← power_add D n j]
  exact layer_scale (co j) (even _ (by omega))

theorem layered_iterate (F : Linear M) (a : Int) (push : ∀ x, Layer a (F x)) :
    ∀ r x, Layer (a^r) (power F r x) := by
  intro r
  induction r with
  | zero =>
    intro x
    exact ⟨x, by change x = (a^0) • x; rw [Int.pow_zero, IntModule.one_zsmul]⟩
  | succ r ih =>
    intro x
    obtain ⟨u, hu⟩ := ih x
    obtain ⟨v, hv⟩ := push u
    refine ⟨v, ?_⟩
    change F (power F r x) = (a^(r+1)) • v
    rw [hu, F.onScale, hv, Int.pow_succ, IntModule.mul_zsmul]

theorem block_power (D : Linear M) (n w : Nat) (x : M) :
    power (power D n) w x = power D (n*w) x := by
  induction w with
  | zero => simp only [Nat.mul_zero]; rfl
  | succ w ih =>
    change power D n (power (power D n) w x) = power D (n*(w+1)) x
    rw [ih, ← power_add D n (n*w) x, Nat.mul_succ, Nat.add_comm n (n*w)]
def WordTorsion (M : Type u) [IntModule M] (w : Nat) : Prop := ∀ x : M, ((2:Int)^w) • x = 0
theorem internal_halving_to_test {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (power D n x)) : power D (n*w) h = 0 := by
  obtain ⟨v, eq⟩ := layered_iterate (power D n) 2 half w h
  rw [block_power, word v] at eq
  exact eq
theorem membership_test {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (gen : Generated D h n) :
    (∃ d, power D d h = 0) ↔ power D (n*w) h = 0 :=
  ⟨fun finite => internal_halving_to_test word (finite_to_internal_halving gen finite),
    fun tested => ⟨n*w, tested⟩⟩
theorem membership_via_internal_layer {D : Linear M} {h : M} {n w : Nat}
    (word : WordTorsion M w) (gen : Generated D h n) :
    (∃ d, power D d h = 0) ↔ ∀ x, Layer 2 (power D n x) :=
  ⟨finite_to_internal_halving gen, fun half => ⟨n*w, internal_halving_to_test word half⟩⟩

/-- I + D が 1 ステップの遷移。 -/
def advance (D : Linear M) : Linear M where
  apply x := x+D x
  onZero := by simp only [D.onZero,AddCommMonoid.add_zero]
  onAdd x y := by simp only [D.onAdd]; grind
  onScale k x := by simp only [D.onScale,IntModule.zsmul_add]

def difference (A : Linear M) : Linear M where
  apply x := A x-x
  onZero := by simp only [A.onZero,AddCommGroup.sub_self]
  onAdd x y := by simp only [A.onAdd]; grind
  onScale k x := by simp only [A.onScale,IntModule.zsmul_sub]

def phaseDiff (A : Linear M) (p : Nat) : Linear M := difference (power A p)
def strideExponent (n : Nat) : Nat :=
  if n ≤ 2^n.log2 then n.log2 else n.log2+1
theorem dyadic_stride_enough (n : Nat) : n ≤ 2^strideExponent n := by
  unfold strideExponent
  split
  · next small => exact small
  · exact Nat.le_of_lt Nat.lt_log2_self

-- 2 のべき乗回だけ進めると、偶数倍を除いて I + D^p になる。
theorem dyadic_approx (D : Linear M) (r : Nat) :
    ∀ x, ∃ z : M, power (advance D) (2^r) x = x+power D (2^r) x+(2:Int) • z := by
  induction r with
  | zero =>
    intro x
    refine ⟨0, ?_⟩
    change x+D x = x+D x+(2:Int) • (0:M)
    rw [IntModule.zsmul_zero, AddCommMonoid.add_zero]
  | succ r ih =>
    intro x
    let R := power (advance D) (2^r)
    let T := power D (2^r)
    obtain ⟨u, hu⟩ := ih x
    obtain ⟨v, hv⟩ := ih (R x)
    change R x = x+T x+(2:Int) • u at hu
    change R (R x) = R x+T (R x)+(2:Int) • v at hv
    refine ⟨T x+u+T u+v, ?_⟩
    rw [Nat.two_pow_succ, power_add, power_add]
    change R (R x) = x+T (T x)+(2:Int) • (T x+u+T u+v)
    rw [hv, hu, T.onAdd, T.onAdd, T.onScale]
    grind

theorem dyadic_suffices {D : Linear M} {n r : Nat} (size : n ≤ 2^r)
    (half : ∀ x, Layer 2 (power D n x)) : ∀ x, Layer 2 (phaseDiff (advance D) (2^r) x) := by
  intro x
  have hd : Layer 2 (power D (2^r) x) := by
    have e : n+(2^r-n) = 2^r := by omega
    rw [← e, power_add]
    exact half _
  obtain ⟨v, hv⟩ := hd
  obtain ⟨u, hu⟩ := dyadic_approx D r x
  refine ⟨v+u, ?_⟩
  change power (advance D) (2^r) x-x = (2:Int) • (v+u)
  rw [hu, hv, IntModule.zsmul_add]
  grind

-- さらに 2 倍の刻みにすると、差分は加群内で 4 の倍数になる。
theorem doubled_internal_layer (A : Linear M) (p : Nat)
    (half : ∀ x, Layer 2 (phaseDiff A p x)) : ∀ x, Layer 4 (phaseDiff A (p+p) x) := by
  intro x
  let P := power A p
  obtain ⟨u, hu⟩ := half x
  obtain ⟨v, hv⟩ := half u
  change P x-x = (2:Int) • u at hu
  change P u-u = (2:Int) • v at hv
  have xeq : P x = x+(2:Int) • u := by grind
  have ueq : P u = u+(2:Int) • v := by grind
  refine ⟨u+v, ?_⟩
  change power A (p+p) x-x = (4:Int) • (u+v)
  rw [power_add]
  change P (P x)-x = (4:Int) • (u+v)
  rw [xeq, P.onAdd, P.onScale, xeq, ueq]
  grind

private theorem word_layer_zero {w k : Nat} (word : WordTorsion M w) (later : w ≤ k)
    {x : M} (h : Layer ((2:Int)^k) x) : x = 0 := by
  obtain ⟨y, hy⟩ := h
  have e : w+(k-w) = k := by omega
  rw [hy, ← e, Int.pow_add, IntModule.mul_zsmul, word _]
theorem phase_degree {A : Linear M} {p w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (phaseDiff A p x)) :
    ∀ i, w ≤ i → ∀ x, power (phaseDiff A p) i x = 0 := by
  intro i late x
  exact word_layer_zero word late (layered_iterate _ 2 half i x)
theorem doubled_phase_degree {A : Linear M} {p w : Nat}
    (word : WordTorsion M w) (half : ∀ x, Layer 2 (phaseDiff A p x)) :
    ∀ i, w ≤ 2*i → ∀ x, power (phaseDiff A (p+p)) i x = 0 := by
  intro i late x
  have four := layered_iterate (phaseDiff A (p+p)) 4 (doubled_internal_layer A p half) i x
  have e : (4:Int)^i = (2:Int)^(2*i) := by rw [Int.pow_mul]; rfl
  rw [e] at four
  exact word_layer_zero word late four

/-! ## 加群の判定から実際の整数列まで -/
def differences : Nat → (Nat → M) → Nat → M
  | 0, v => v
  | n+1, v => differences n (fun j => v (j+1) - v j)
theorem orbit_difference (A : Linear M) (h : M) (n k : Nat) :
    differences n (fun j => power A j h) k = power A k (power (difference A) n h) := by
  induction n generalizing h with
  | zero => rfl
  | succ n ih =>
    have e : (fun j => power A (j+1) h - power A j h) =
        (fun j => power A j (difference A h)) := by
      funext j
      rw [power_add A j 1]
      have eq : A h = h + difference A h := by change A h = h + (A h-h); grind
      change power A j (A h) - power A j h = _
      rw [eq, (power A j).onAdd]
      grind
    rw [differences, e, ih, power_add (difference A) n 1]
    rfl

theorem exact_finite_difference_membership (A : Linear M) (h : M) {r w : Nat}
    (word : WordTorsion M w) (gen : Generated (difference A) h r) :
    (∃ n, ∀ k, differences n (fun j => power A j h) k = 0) ↔
      power (difference A) (r*w) h = 0 := by
  rw [← membership_test word gen]
  constructor
  · rintro ⟨n, all⟩
    exact ⟨n, (orbit_difference A h n 0).symm.trans (all 0)⟩
  · rintro ⟨n, zero⟩
    exact ⟨n, fun k => by rw [orbit_difference, zero, (power A k).onZero]⟩

/-- 読み出しは 2^w を法として差を保てばよい。代表元は任意。 -/
def Reads (w : Nat) (read : M → Int) : Prop := ∀ x y, W w ∣ read (x-y) - (read x - read y)
end Dyadic.Orbit

-- Coordinates
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]
/-! ## 有限語の座標から生成数を得る
観測軌道は状態空間全体を生成しなくてよい。まず、m 個の座標で区別できる
加群で、2 倍を含む部分加群の真の増加が m 回を越えないことを示す。
-/
structure Coordinates (M : Type u) [IntModule M] (w m : Nat) where
  read : Nat → M → Int
  linear : ∀ i, i < m → Reads w (read i)
  detect : ∀ x, (∀ i, i < m → W w ∣ read i x) → x = 0
theorem read_scale {w : Nat} {f : M → Int} (law : Reads w f) (c : Int) (x : M) :
    W w ∣ f (c • x) - c*f x := by
  have zero := law 0 0
  rw [AddCommGroup.sub_self, Int.sub_self, Int.sub_zero] at zero
  have add (a b : M) : W w ∣ f (a+b) - (f a + f b) := by
    have e := Int.dvd_sub (law a (0-b)) (Int.dvd_add (law 0 b) zero)
    rw [show a-(0-b) = a+b by grind] at e
    obtain ⟨q,eq⟩ := e; exact ⟨q, by omega⟩
  have nat (n : Nat) : W w ∣ f ((n : Int) • x) - n*f x := by
    induction n with
    | zero => simpa [IntModule.zero_zsmul] using zero
    | succ n ih =>
      rw [Int.natCast_add, Int.natCast_one, IntModule.add_zsmul, IntModule.one_zsmul,
        Int.add_mul, Int.one_mul]
      have e := Int.dvd_add (add ((n : Int) • x) x) ih
      obtain ⟨q,eq⟩ := e; exact ⟨q, by omega⟩
  rw [show c = (c.toNat : Int) - ↑(-c).toNat by omega,
    IntModule.sub_zsmul, Int.sub_mul]
  have e := Int.dvd_add (law ((c.toNat : Int) • x) ((↑(-c).toNat : Int) • x))
    (Int.dvd_sub (nat c.toNat) (nat (-c).toNat))
  obtain ⟨q,eq⟩ := e; exact ⟨q, by omega⟩

theorem read_combine {w : Nat} {f : M → Int} (law : Reads w f) (a b : Int) (x y : M)
    (h : W w ∣ a*f x - b*f y) : W w ∣ f (a • x - b • y) := by
  have e := Int.dvd_add (law (a • x) (b • y))
    (Int.dvd_add (Int.dvd_sub (read_scale law a x) (read_scale law b y)) h)
  obtain ⟨q,eq⟩ := e; exact ⟨q, by omega⟩
structure Closed (P : M → Prop) : Prop where
  zero : P 0
  add : ∀ {x y}, P x → P y → P (x+y)
  mul : ∀ (c : Int) {x}, P x → P (c • x)
theorem Closed.sub {P : M → Prop} (s : Closed P) {x y} (a : P x) (b : P y) : P (x-y) := by
  have e := s.add a (s.mul (-1) b)
  rwa [IntModule.neg_zsmul, IntModule.one_zsmul, ← AddCommGroup.sub_eq_add_neg] at e
private theorem earliest_min (f : Nat → Nat) (n : Nat) :
    ∃ j, j ≤ n ∧ ∀ i, i ≤ n → f j ≤ f i ∧ (i < j → f j < f i) := by
  induction n with
  | zero => exact ⟨0, by omega, by intro i hi; rw [show i = 0 by omega]; omega⟩
  | succ n ih =>
    obtain ⟨j, le, best⟩ := ih
    by_cases improves : f (n+1) < f j
    · refine ⟨n+1, by omega, fun i hi => ?_⟩
      rcases Nat.lt_or_eq_of_le hi with l | rfl
      · have := best i (by omega); omega
      · omega
    · refine ⟨j, by omega, fun i hi => ?_⟩
      rcases Nat.lt_or_eq_of_le hi with l | rfl
      · exact best i (by omega)
      · omega

-- 最小の位数が同じなら先に出た座標を選ぶ。前の列を直す係数は必ず偶数。
private theorem pivot (w n : Nat) (a : Nat → Int) :
    ∃ (p : Nat) (u : Int) (b : Nat → Int), p ≤ n ∧ u % 2 = 1 ∧
      ∀ i, i ≤ n → (i < p → (2 : Int) ∣ b i) ∧ W w ∣ u*a i - b i*a p := by
  obtain ⟨p, hp, best⟩ := earliest_min (fun i => valuation w (a i)) n
  let k := valuation w (a p)
  have first (i : Nat) (hi : i ≤ n) := (valuation_iff w k (a i)).mp (best i hi).1
  by_cases full : w ≤ k
  · refine ⟨p, 1, fun _ => 0, hp, by decide, fun i hi => ⟨by simp, ?_⟩⟩
    simpa using weaken full (first i hi).2
  obtain ⟨u, hu⟩ := (first p hp).2
  have odd : u%2 = 1 := by
    by_cases d : (2 : Int) ∣ u
    · have bad : W (k+1) ∣ a p := by
        rw [hu, W, Int.pow_succ]
        exact Int.mul_dvd_mul (Int.dvd_refl _) d
      have := (valuation_iff w (k+1) (a p)).mpr ⟨by omega, bad⟩
      unfold k at *
      omega
    · omega
  refine ⟨p, u, fun i => a i / W k, hp, odd, fun i hi => ⟨fun lt => ?_, ?_⟩⟩
  · have big := ((valuation_iff w (k+1) (a i)).mp ((best i hi).2 lt)).2
    obtain ⟨t, ht⟩ := big
    dsimp only
    rw [ht, W, Int.pow_succ, Int.mul_assoc, Int.mul_ediv_cancel_left _ (Int.ne_of_gt (Int.pow_pos (by decide)))]
    exact Int.dvd_mul_right ..
  · have e := Int.mul_ediv_cancel' (first i hi).2
    exact ⟨0, by grind⟩

private theorem dimension {w m : Nat} (coord : Coordinates M w m) (n : Nat) (le : n ≤ m)
    (v : Nat → M) (P : Nat → M → Prop)
    (closed : ∀ i, Closed (P i)) (even : ∀ i (x : M), P i ((2 : Int) • x))
    (mono : ∀ i j, i ≤ j → ∀ x, P i x → P j x)
    (early : ∀ i j, i < j → P j (v i))
    (tail : ∀ j, j ≤ n → ∀ i, n ≤ i → i < m → W w ∣ coord.read i (v j)) :
    ∃ i, i ≤ n ∧ P i (v i) := by
  induction n generalizing v P with
  | zero =>
    refine ⟨0, Nat.le_refl _, ?_⟩
    rw [coord.detect (v 0) (fun i hi => tail 0 (by omega) i (by omega) hi)]
    exact (closed _).zero
  | succ n ih =>
    obtain ⟨p,u,b,hp,hu,hb⟩ := pivot w (n+1) (fun i => coord.read n (v i))
    let idx := fun i => if i < p then i else i+1
    have strict (i j : Nat) (lt : i < j) : idx i < idx j := by unfold idx; split <;> split <;> omega
    have range (i : Nat) (h : i ≤ n) : idx i ≤ n+1 := by unfold idx; split <;> omega
    let y := fun i => u • v (idx i) - b (idx i) • v p
    have same (i : Nat) (hi : i ≤ n) : P (idx i) (v (idx i) - y i) := by
      have diff : P (idx i) ((1-u) • v (idx i)) := by
        obtain ⟨q,hq⟩ := (show (2 : Int) ∣ 1-u by omega)
        rw [hq, IntModule.mul_zsmul]
        exact even ..
      have fixP : P (idx i) (b (idx i) • v p) := by
        by_cases lt : p < idx i
        · exact (closed _).mul _ (early _ _ lt)
        · have earlier : idx i < p := by unfold idx at *; split at lt <;> split <;> omega
          obtain ⟨q,eq⟩ := (hb _ (range i hi)).1 earlier
          rw [eq, IntModule.mul_zsmul]; exact even ..
      rw [IntModule.sub_zsmul, IntModule.one_zsmul] at diff
      unfold y
      rw [show v (idx i) - (u • v (idx i) - b (idx i) • v p) =
        v (idx i) - u • v (idx i) + b (idx i) • v p by grind]
      exact (closed _).add diff fixP
    obtain ⟨j,hj,hit⟩ := ih (by omega) y (fun i => P (idx i)) (fun _ => closed _)
      (fun _ => even _) (fun i j h => mono _ _ (by unfold idx; split <;> split <;> omega))
      (by
        intro i j lt
        by_cases h : i ≤ n
        · have s := (closed _).sub (early _ _ (strict i j lt))
            (mono _ _ (Nat.le_of_lt (strict i j lt)) _ (same i h))
          simpa [show v (idx i) - (v (idx i) - y i) = y i by grind] using s
        · have ap : p < idx j := by unfold idx; split <;> omega
          exact (closed _).sub ((closed _).mul _ (early _ _ (strict i j lt)))
            ((closed _).mul _ (early _ _ ap)))
      (by
        intro j hj i lo hi
        apply read_combine (coord.linear i hi)
        rcases Nat.eq_or_lt_of_le lo with rfl | gt
        · exact (hb _ (range j hj)).2
        · exact Int.dvd_sub (Int.dvd_mul_of_dvd_right (tail _ (range j hj) i gt hi))
            (Int.dvd_mul_of_dvd_right (tail _ hp i gt hi)))
    refine ⟨idx j, range j hj, ?_⟩
    have h := (closed _).add (same _ hj) hit
    simpa [show v (idx j) - y j + y j = v (idx j) by grind] using h

def Span (v : Nat → M) (n : Nat) (x : M) :=
  ∃ a : Nat → Int, x = sumM (fun i => a i • v i) n
private theorem span_closed (v : Nat → M) (n : Nat) : Closed (Span v n) := by
  constructor
  · refine ⟨fun _ => 0, ?_⟩
    induction n with
    | zero => rfl
    | succ n ih => rw [sumM, ← ih, IntModule.zero_zsmul, AddCommMonoid.add_zero]
  · rintro _ _ ⟨a,rfl⟩ ⟨b,rfl⟩
    refine ⟨fun i => a i + b i, ?_⟩
    induction n with
    | zero => exact AddCommMonoid.add_zero _
    | succ n ih =>
      rw [sumM, sumM, sumM, IntModule.add_zsmul, ← ih]
      grind
  · rintro k _ ⟨a,rfl⟩
    refine ⟨fun i => k*a i, ?_⟩
    induction n with
    | zero => exact IntModule.zsmul_zero k
    | succ n ih => rw [sumM, sumM, IntModule.zsmul_add, ih, IntModule.mul_zsmul]

theorem span_induct {P : M → Prop} (cl : Closed P) {n : Nat} {v : Nat → M}
    (early : ∀ i, i < n → P (v i)) {x : M} (hx : Span v n x) : P x := by
  obtain ⟨a,rfl⟩ := hx
  induction n with
  | zero => exact cl.zero
  | succ n ih => exact cl.add (ih (fun i h => early i (by omega))) (cl.mul _ (early n (by omega)))
private theorem span_mem (v : Nat → M) (i n : Nat) (lt : i < n) : Span v n (v i) := by
  refine ⟨fun j => if i = j then 1 else 0, ?_⟩
  have z (m : Nat) (le : m ≤ i) :
      sumM (fun j => (if i = j then (1 : Int) else 0) • v j) m = 0 := by
    induction m with
    | zero => rfl
    | succ m ih =>
      rw [sumM, ih (by omega), ite_eq_right (by omega), IntModule.zero_zsmul, AddCommMonoid.add_zero]
  induction n with
  | zero => omega
  | succ n ih =>
    rw [sumM]
    dsimp only
    by_cases eq : i = n
    · subst n
      rw [z _ (by omega), ite_eq_left rfl, IntModule.one_zsmul, AddCommMonoid.zero_add]
    · rw [ite_eq_right eq, IntModule.zero_zsmul, AddCommMonoid.add_zero, ← ih (by omega)]

private def modTwo (v : Nat → M) (n : Nat) (x : M) := ∃ a b : M, Span v n a ∧ x = a + (2 : Int) • b
private theorem modTwo_closed (v : Nat → M) (n : Nat) : Closed (modTwo v n) := by
  have cl := span_closed v n
  constructor
  · exact ⟨0,0,cl.zero,by rw [IntModule.zsmul_zero, AddCommMonoid.add_zero]⟩
  · rintro _ _ ⟨a,b,ha,rfl⟩ ⟨c,d,hc,rfl⟩
    exact ⟨_, b+d, cl.add ha hc, by rw [IntModule.zsmul_add]; grind⟩
  · rintro k _ ⟨a,b,ha,rfl⟩
    refine ⟨_, k • b, cl.mul k ha, ?_⟩
    rw [IntModule.zsmul_add, ← IntModule.mul_zsmul, ← IntModule.mul_zsmul, Int.mul_comm k 2]
private theorem modTwo_mem (v : Nat → M) (i j : Nat) (lt : i < j) : modTwo v j (v i) :=
  ⟨_, 0, span_mem v i j lt, by rw [IntModule.zsmul_zero, AddCommMonoid.add_zero]⟩

/-- 軌道が張る加群なら、座標数だけの先頭項で加群全体を生成できる。 -/
private theorem generated {w m : Nat} (word : WordTorsion M w) (coord : Coordinates M w m)
    (D : Linear M) (h : M) (cyclic : ∀ P : M → Prop, Closed P → P h →
      (∀ x, P x → P (D x)) → ∀ x, P x) : Generated D h m := by
  let v := fun i => power D i h
  have grow (i j : Nat) (le : i ≤ j) (x : M) (mem : Span v i x) : Span v j x :=
    span_induct (span_closed v j) (fun k hk => span_mem v k j (by omega)) mem
  obtain ⟨n,hn,dep⟩ := dimension coord m (Nat.le_refl _) v (modTwo v) (modTwo_closed v)
    (fun i x => ⟨0,x,(span_closed v i).zero,by rw [AddCommMonoid.zero_add]⟩)
    (by rintro i j le _ ⟨a,b,ha,rfl⟩; exact ⟨a,b,grow i j le _ ha,rfl⟩)
    (modTwo_mem v) (by intros; omega)
  have upto (j : Nat) (le : j ≤ n) : modTwo v n (v j) := by
    rcases Nat.lt_or_eq_of_le le with lt | rfl
    · exact modTwo_mem v j n lt
    · exact dep
  have cl := modTwo_closed v n
  have stable : ∀ x, modTwo v n x → modTwo v n (D x) := by
    rintro _ ⟨a,b,ha,rfl⟩
    have pre : Closed (fun x => modTwo v n (D x)) := by
      refine ⟨?_, ?_, ?_⟩
      · rw [D.onZero]; exact cl.zero
      · intro x y hx hy; rw [D.onAdd]; exact cl.add hx hy
      · intro k x hx; rw [D.onScale]; exact cl.mul k hx
    rw [D.onAdd, D.onScale]
    exact cl.add (span_induct pre (fun i hi => upto (i+1) hi) ha)
      ⟨0,_,(span_closed v n).zero, (AddCommMonoid.zero_add _).symm⟩
  have all := cyclic _ cl (upto 0 (Nat.zero_le _)) stable
  have lift (r : Nat) (x : M) : ∃ a b, Span v n a ∧ x = a + W r • b := by
    induction r with
    | zero =>
      exact ⟨0,x,(span_closed v n).zero,by simp [W, IntModule.one_zsmul, AddCommMonoid.zero_add]⟩
    | succ r ih =>
      obtain ⟨a,b,ha,e⟩ := ih
      obtain ⟨c,d,hc,f⟩ := all b
      refine ⟨_,d,(span_closed v n).add ha ((span_closed v n).mul (W r) hc), ?_⟩
      rw [e, f, IntModule.zsmul_add, W, W, Int.pow_succ, IntModule.mul_zsmul, AddCommMonoid.add_assoc]
  intro x
  obtain ⟨a,b,ha,eq⟩ := lift w x
  rw [W, word, AddCommMonoid.add_zero] at eq
  exact grow n m hn _ (eq.symm ▸ ha)

-- 軌道が張る部分加群は証明の内部だけで使う。
inductive Reach (D : Linear M) (h : M) : M → Prop
  | base : Reach D h h
  | zero : Reach D h 0
  | add {x y} : Reach D h x → Reach D h y → Reach D h (x+y)
  | mul (k : Int) {x} : Reach D h x → Reach D h (k • x)
  | step {x} : Reach D h x → Reach D h (D x)
abbrev Hull (D : Linear M) (h : M) := {x // Reach D h x}
private instance hullModule (D : Linear M) (h : M) : IntModule (Hull D h) where
  zero := ⟨0,.zero⟩
  add x y := ⟨x.val+y.val,.add x.property y.property⟩
  neg x := ⟨-x.val,by simpa [IntModule.neg_zsmul, IntModule.one_zsmul] using Reach.mul (-1) x.property⟩
  sub x y := ⟨x.val-y.val,(Closed.sub (P := Reach D h)
    ⟨.zero, fun a b => .add a b, fun i {_} z => .mul i z⟩ x.property y.property)⟩
  nsmul := ⟨fun n x => ⟨(n : Int) • x.val,.mul _ x.property⟩⟩
  zsmul := ⟨fun z x => ⟨z • x.val,.mul _ x.property⟩⟩
  add_zero x := Subtype.ext (AddCommMonoid.add_zero x.val)
  add_comm x y := Subtype.ext (AddCommMonoid.add_comm x.val y.val)
  add_assoc x y z := Subtype.ext (AddCommMonoid.add_assoc x.val y.val z.val)
  neg_add_cancel x := Subtype.ext (AddCommGroup.neg_add_cancel x.val)
  sub_eq_add_neg x y := Subtype.ext (AddCommGroup.sub_eq_add_neg x.val y.val)
  zero_zsmul x := Subtype.ext (IntModule.zero_zsmul x.val)
  one_zsmul x := Subtype.ext (IntModule.one_zsmul x.val)
  add_zsmul i j x := Subtype.ext (IntModule.add_zsmul i j x.val)
  zsmul_natCast_eq_nsmul _ _ := rfl

def restrict (D : Linear M) (h : M) : Linear (Hull D h) where
  apply x := ⟨D x.val, .step x.property⟩
  onZero := Subtype.ext D.onZero
  onAdd x y := Subtype.ext (D.onAdd x.val y.val)
  onScale k x := Subtype.ext (D.onScale k x.val)
theorem generate_hull {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (D : Linear M) (h : M) : Generated (restrict D h) ⟨h,.base⟩ r := by
  let sub : Coordinates (Hull D h) w r :=
    ⟨fun i x => co.read i x.val, fun i hi x y => co.linear i hi x.val y.val,
      fun x ok => Subtype.ext (co.detect x.val ok)⟩
  apply generated (fun x => Subtype.ext (word x.val)) sub
  intro P cl init step x
  obtain ⟨x, hx⟩ := x
  induction hx with
  | base => exact init
  | zero => exact cl.zero
  | add _ _ a b => exact cl.add a b
  | mul k _ a => exact cl.mul k a
  | step _ a => exact step _ a

theorem restrict_power (D : Linear M) (h : M) (i : Nat) (x : Hull D h) :
    (power (restrict D h) i x).val = power D i x.val ∧
    (power (advance (restrict D h)) i x).val = power (advance D) i x.val := by
  induction i with
  | zero => exact ⟨rfl,rfl⟩
  | succ i ih =>
    constructor
    · exact congrArg D.apply ih.1
    · exact congrArg (advance D).apply ih.2

/-- 全状態に対する Generated を仮定せず、座標数が軌道の漸化式の次数上限になる。 -/
theorem coordinate_recurrence {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (D : Linear M) (h : M) : ∃ c, Recurrence r c (fun i => power D i h) := by
  obtain ⟨c, law⟩ := recurrence_of_generated (generate_hull word co D h)
  refine ⟨c, fun k => ?_⟩
  let v : Nat → Hull D h := fun i => power (restrict D h) i ⟨h,.base⟩
  have eq (i : Nat) : (v i).val = power D i h := (restrict_power ..).1
  have sum (n : Nat) : (sumM (fun i => c i • v (k+i)) n).val =
      sumM (fun i => c i • power D (k+i) h) n := by
    induction n with
    | zero => rfl
    | succ n ih =>
      change (sumM (fun i => c i • v (k+i)) n).val + c n • (v (k+n)).val = _
      rw [ih,eq]; rfl
  exact (eq (k+r)).symm.trans ((congrArg Subtype.val (law k)).trans (sum r))

theorem kernel_closed {w q : Nat} {f : M → Int} (law : Reads w f) (le : q ≤ w) :
    Closed (fun x => W q ∣ f x) := by
  have z := law 0 0
  rw [AddCommGroup.sub_self, Int.sub_self, Int.sub_zero] at z
  have sub {x y : M} (hx : W q ∣ f x) (hy : W q ∣ f y) : W q ∣ f (x-y) :=
    (shadow (weaken le (law ..))).mpr (Int.dvd_sub hx hy)
  refine ⟨weaken le z, ?_, fun c {_} h =>
    (shadow (weaken le (read_scale law c _))).mpr (Int.dvd_mul_of_dvd_right h)⟩
  intro x y hx hy
  rw [show x+y = x-(0-y) by grind]
  exact sub hx (sub (weaken le z) hy)

/-- 最初の r 回が零なら、全生成元、従って全観測が零になる。 -/
theorem zero_from_prefix {w r : Nat} {D : Linear M} {h : M} {read : M → Int}
    (gen : Generated D h r) (law : Reads w read)
    (init : ∀ j, j < r → W w ∣ read (power (advance D) j h)) : ∀ x, W w ∣ read x := by
  let Z := fun x => W w ∣ read x
  have cl := kernel_closed law (Nat.le_refl _)
  let A := advance D
  have triangle (i j : Nat) (lt : j+i < r) : Z (power A j (power D i h)) := by
    induction i generalizing j with
    | zero => exact init _ lt
    | succ i ih =>
      let u := power D i h
      change Z (power A j (D u))
      have off := ih (j+1) (by omega)
      rw [power_add A j 1] at off
      change Z (power A j (u + D u)) at off
      rw [(power A j).onAdd] at off
      have e := cl.sub off (ih j (by omega))
      change Z (power A j u + power A j (D u) - power A j u) at e
      rwa [show power A j u + power A j (D u) - power A j u = power A j (D u) by grind] at e
  intro x
  exact span_induct cl (v:=fun i => power D i h) (fun i hi => triangle i 0 (by omega)) (gen x)
end Dyadic.Orbit

-- Orbit
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]
/-! ## 線形遷移の観測
入口は locate。短い区間を直接調べ、長い区間では観測の差分を検査してから外挿する。
-/
private theorem read_diff {w : Nat} {read : M → Int} (law : Reads w read)
    (n : Nat) {f : Nat → Int} {v : Nat → M} (e : ∀ j, W w ∣ f j - read (v j)) :
    ∀ k, W w ∣ diff n f k - read (differences n v k) := by
  induction n generalizing f v with
  | zero => exact e
  | succ n ih =>
    apply ih (v := fun j => v (j+1) - v j) (f := delta f)
    intro j
    obtain ⟨q, eq⟩ := Int.dvd_sub (Int.dvd_sub (e (j+1)) (e j)) (law (v (j+1)) (v j))
    exact ⟨q, by unfold delta; omega⟩

theorem admitted_of_phase {w n s : Nat} {A : Linear M} {h : M} {read : M → Int}
    (law : Reads w read) (dead : ∀ x, power (phaseDiff A s) n x = 0) :
    Admitted w n s (fun j => read (power A j h)) := by
  intro r _ k
  let v := fun j => power (power A s) j (power A r h)
  have e (j : Nat) : W w ∣ read (power A (j*s+r) h) - read (v j) := by
    unfold v
    rw [block_power, power_add A (j*s) r, Nat.mul_comm s j, Int.sub_self]
    exact Int.dvd_zero _
  have d := read_diff law n (f := fun j => read (power A (j*s+r) h)) (v := v) e k
  have z := law 0 0
  rw [AddCommGroup.sub_self, Int.sub_self, Int.sub_zero] at z
  have hv : differences n v k = 0 := by
    rw [orbit_difference, show power (difference (power A s)) n (power A r h) = 0 from dead _,
        (power (power A s) k).onZero]
  rw [hv] at d
  exact (shadow d).mpr z

def singleStride (r : Nat) := 2^strideExponent r
def stride (r : Nat) := singleStride r + singleStride r
def phaseStep (r : Nat) (twice : Bool) := if twice then stride r else singleStride r
def samplesPerPhase (w : Nat) (twice : Bool) := if twice then (w+1)/2 else w
theorem admitted {w r : Nat} {D : Linear M} {h : M} {read : M → Int}
    (word : WordTorsion M w) (gen : Generated D h r) (law : Reads w read)
    (test : power D (r*w) h = 0) (twice : Bool := true) :
    Admitted w (samplesPerPhase w twice) (phaseStep r twice)
      (fun j => read (power (advance D) j h)) := by
  have half := finite_to_internal_halving gen ⟨r*w,test⟩
  have even := dyadic_suffices (dyadic_stride_enough r) half
  cases twice
  · exact admitted_of_phase law (phase_degree word even w (Nat.le_refl _))
  · exact admitted_of_phase law (doubled_phase_degree word even ((w+1)/2) (by omega))

/-! ### 短い区間は状態を持ち回り、棄却時にも履歴を保存しない。 -/
def walk (A : Linear M) (hit : M → Bool) : Nat → Nat → M → Option Nat
  | 0, _, _ => none
  | n+1, i, x =>
    if hit x then some i else if n = 0 then none else walk A hit n (i+1) (A x)
theorem walk_eq (A : Linear M) (hit : M → Bool) (h : M) (n i : Nat) :
    walk A hit n i (power A i h) = scanFrom (fun j => hit (power A j h)) i n := by
  induction n generalizing i with
  | zero => rfl
  | succ n ih =>
    rw [walk, scanFrom]
    split
    · rfl
    · split
      · next e => subst n; rfl
      · exact ih (i+1)

/-! ### 差分法の適用外でも、同じ状態が戻れば止める
Brent 法の比較点を 0, 1, 3, 7, … に移す。記憶するのは比較点と現在の状態だけ。
-/
private def cycleFrom [DecidableEq M] (A : Linear M) (hit : M → Bool) :
    Nat → Nat → M → Nat → M → Option Nat
  | 0, _, _, _, _ => none
  | n+1, i, x, j, old =>
    if hit x then some i else
    if n = 0 ∨ j < i ∧ x = old then none else
    if i = 2*j+1 then cycleFrom A hit n (i+1) (A x) i x
    else cycleFrom A hit n (i+1) (A x) j old
private theorem loop_quiet (A : Linear M) (hit : M → Bool) (h : M) {i j : Nat} (lt : j < i)
    (again : power A i h = power A j h)
    (quiet : ∀ k, k < i → hit (power A k h) ≠ true) (k : Nat) : hit (power A k h) ≠ true := by
  induction k using Nat.strongRecOn with
  | ind k ih =>
    by_cases early : k < i
    · exact quiet _ early
    have e : power A k h = power A (k-i+j) h := by
      rw [power_add A (k-i) j, ← again, ← power_add, Nat.sub_add_cancel (by omega)]
    rw [e]
    exact ih _ (by omega)

def cycle [DecidableEq M] (A : Linear M) (hit : M → Bool) (B : Nat) (h : M) :=
  cycleFrom A hit B 0 h 0 h
theorem cycle_eq [DecidableEq M] (A : Linear M) (hit : M → Bool) (B : Nat) (h : M) :
    cycle A hit B h = walk A hit B 0 h := by
  let test := fun i => hit (power A i h)
  suffices ∀ n i j, (∀ k, k < i → test k ≠ true) →
      cycleFrom A hit n i (power A i h) j (power A j h) = scanFrom test i n from
    (this B 0 0 (by simp)).trans (walk_eq A hit h B 0).symm
  intro n i j quiet
  induction n generalizing i j with
  | zero => rfl
  | succ n ih =>
    rw [cycleFrom, scanFrom]
    by_cases found : test i = true
    · rw [ite_eq_left found, ite_eq_left found]
    rw [ite_eq_right found, ite_eq_right found]
    have extend : ∀ k, k < i+1 → test k ≠ true := by
      intro k hk
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ hk) with lt | rfl
      · exact quiet k lt
      · exact found
    split
    · next done =>
      rcases done with rfl | ⟨lt,e⟩
      · rfl
      · symm
        have spec := scan_correct test (i+1) n
        cases he : scanFrom test (i+1) n with
        | none => rfl
        | some k => exact (loop_quiet A hit h lt e quiet k (spec.sound k he).2.2).elim
    · split <;> exact ih (i+1) _ extend

/-- F = A^s − I として、順に Fⁱx を観測する。 -/
def collect (A : Linear M) (read : M → Int) : Nat → M → Array Int → Array Int
  | 0, _, a => a
  | n+1, x, a => collect A read n (A x) (a.push (read x))
private theorem collect_eq (A : Linear M) (read : M → Int) (h : M) (n i : Nat) (a : Array Int) :
    (collect A read n (power A i h) a).toList =
      a.toList ++ (List.range n).map (fun j => read (power A (i+j) h)) := by
  induction n generalizing i a with
  | zero => simp [collect]
  | succ n ih =>
    rw [collect, show A (power A i h) = power A (i+1) h by rfl, ih, List.range_succ_eq_map]
    simp [Function.comp_def, Nat.add_assoc, Nat.add_comm 1]

/-! ### 観測の差分だけを調べる
同じ写像を繰り返す箇所では、保存方法を cache で選ぶ。語ベクトルは列を保存する。
-/
def binary (cache : Linear M → Linear M) (A : Linear M) (n : Nat) : Linear M :=
  if n=0 then power A 0 else if n=1 then A else
  let b := binary cache A (n/2)
  let c := cache (comp b b)
  if n%2=0 then c else cache (comp A c)
termination_by n
decreasing_by omega
theorem binary_ok {cache : Linear M → Linear M} (ok : ∀ a, cache a = a)
    (A : Linear M) (n : Nat) : binary cache A n = power A n := by
  induction n using Nat.strongRecOn with
  | ind n ih =>
    rw [binary]
    split
    · next h => rw [h]
    split
    · next h => rw [h]; apply lin_ext; intro; rfl
    dsimp only
    rw [ih _ (by omega),ok]
    split
    · apply lin_ext; intro x
      change power A (n/2) (power A (n/2) x) = _
      rw [← power_add,show n/2+n/2=n by omega]
    · rw [ok]
      apply lin_ext; intro x
      change A (power A (n/2) (power A (n/2) x)) = _
      rw [← power_add]
      change power A (n/2+n/2+1) x = _
      rw [show n/2+n/2+1=n by omega]

theorem phase_value {w : Nat} {read : M → Int} (law : Reads w read)
    (A : Linear M) (h : M) (s a n j : Nat) :
    W w ∣ diff n (phase (fun i => read (power A i h)) s a) j -
      read (power (phaseDiff A s) n (power A (j*s+a) h)) := by
  have shift (f : Nat → Int) (i : Nat) :
      diff i f j = diff i (fun b => f (b+j)) 0 := by
    induction i generalizing f with
    | zero => simp [diff]
    | succ i ih =>
      rw [diff,ih, diff]
      unfold delta; simp [Nat.add_right_comm]
  rw [shift]
  have e (b : Nat) : W w ∣ phase (fun i => read (power A i h)) s a (b+j) -
      read (power (power A s) b (power A (j*s+a) h)) := by
    rw [phase,block_power,← power_add,Nat.add_mul,Nat.add_assoc,Nat.mul_comm b s,Int.sub_self]
    exact Int.dvd_zero _
  have d := read_diff law n (v := fun b => power (power A s) b (power A (j*s+a) h)) e 0
  rw [orbit_difference] at d
  exact d

def preserves (A : Linear M) (h : M) (r w : Nat) : Prop :=
  ∀ g : M → Int, Reads w g → (∀ j, j < r → W w ∣ g (power A j h)) →
    ∀ j, W w ∣ g (power A j h)
theorem preserves_of_coord {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (A : Linear M) (h : M) : preserves A h r w := by
  obtain ⟨c,recA⟩ := coordinate_recurrence word co A h
  intro g law
  have z := kernel_closed law (Nat.le_refl _)
  exact recurrence_closed recA z.zero z.add z.mul
def testPhase (A G : Linear M) (h : M) (read : M → Int) (r w : Nat) :=
  (List.range r).all (fun j => decide (W w ∣ read (G (power A j h))))
theorem accepted {w r : Nat} {A : Linear M} {h : M} {read : M → Int}
    (keep : preserves A h r w) (law : Reads w read) (s n : Nat)
    (ok : testPhase A (power (phaseDiff A s) n) h read r w) :
    ∀ a, Vanishes w n (phase (fun i => read (power A i h)) s a) := by
  let G := power (phaseDiff A s) n
  have gl : Reads w (fun x => read (G x)) := by
    intro x y
    dsimp only
    have e := G.onAdd (x-y) y
    rw [AddCommGroup.sub_add_cancel] at e
    rw [show G (x-y) = G x - G y by grind]
    exact law _ _
  simp only [testPhase,List.all_eq_true,List.mem_range,decide_eq_true_eq] at ok
  exact fun a j => (shadow (phase_value law A h s a n j)).mpr (keep _ gl ok _)

/-- 実行時の係数が、仕様上の三角差分表の先頭列と一致する。 -/
theorem collected {w : Nat} {read : M → Int} (law : Reads w read)
    (A : Linear M) (h : M) (n s a : Nat) :
    compact w (collect (phaseDiff A s) read n (power A a h) #[]).toList =
    compactCoeffs w n (phase (fun i => read (power A i h)) s a) := by
  let f := phase (fun i => read (power A i h)) s a
  let F := phaseDiff A s
  have e := collect_eq F read (power A a h) n 0 #[]
  change (collect F read n (power A a h) #[]).toList = _ at e
  have cs : reduce w (collect F read n (power A a h) #[]).toList = reduce w (coeffs n f) := by
    rw [e]
    apply List.ext_getElem
    · simp [reduce,coeffs_length]
    intro i hi hj
    simp only [reduce, List.nil_append,List.getElem_map,List.getElem_range,Nat.zero_add]
    rw [coeff_at,Int.emod_eq_emod_iff_emod_sub_eq_zero,← Int.dvd_iff_emod_eq_zero,← Int.neg_sub]
    exact Int.dvd_neg.mpr (by simpa using phase_value law A h s a i 0)
  rw [compactCoeffs_eq]; exact congrArg trim cs

theorem testPhase_iff {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (A : Linear M) (h : M) {read : M → Int} (law : Reads w read) {s : Nat} (pos : 0<s) (n : Nat) :
    testPhase A (power (phaseDiff A s) n) h read r w = true ↔
      Admitted w n s (fun j => read (power A j h)) := by
  refine ⟨fun ok a _ => accepted (preserves_of_coord word co A h) law s n ok a, fun ok => ?_⟩
  simp only [testPhase,List.all_eq_true,decide_eq_true_eq]
  intro j _
  have e := (shadow (phase_value law A h s (j%s) n (j/s))).mp (ok _ (Nat.mod_lt j pos) (j/s))
  rwa [Nat.mul_comm,Nat.add_comm,Nat.mod_add_div] at e
private def fastPhases (A F : Linear M) (h : M) (read : M → Int) (n s w B : Nat) :=
  mergePhases s B fun a b =>
    let cs := (collect F read n (power A a h) #[]).toList
    clip b (solve w true cs)
private theorem fastPhases_ok {w : Nat} {read : M → Int} (law : Reads w read)
    (A : Linear M) (h : M) (n s B : Nat)
    (ok : ∀ a, Vanishes w n (phase (fun i => read (power A i h)) s a)) :
    fastPhases A (phaseDiff A s) h read n s w B =
      search w true n s B (fun i => read (power A i h)) := by
  unfold fastPhases search
  congr 1
  funext a b
  let f := phase (fun i => read (power A i h)) s a
  dsimp only
  have eq : solve w true (collect (phaseDiff A s) read n (power A a h) #[]).toList =
      solve w true (coeffs n f) := by simp only [solve,ite_true,collected law,compactCoeffs_eq];rfl
  rw [eq]
  exact (((solve_correct w true (coeffs n f)).bounded _).congr
    (fun j => and_congr_right fun _ => iff_congr (shadow (interpolate w n f j (.inr (ok a)))) Iff.rfl)).unique
    (local_correct true (.inr (ok a)))

/-- 非零は先頭 r 項まで。零は観測の第 n 差分が消える場合だけ外挿する。 -/
def locate [DecidableEq M] (cache : Linear M → Linear M)
    (A : Linear M) (h : M) (read : M → Int) (w r B : Nat) (want twice : Bool) :=
  let hit := fun x => decide (W w ∣ read x) == want
  let n := samplesPerPhase w twice
  let s := phaseStep r twice
  if !want then walk A hit (min r B) 0 h
  else if B ≤ n*s then cycle A hit B h else
    let F := cache (difference (binary cache A s))
    if testPhase A (binary cache F n) h read r w then fastPhases A F h read n s w B
    else cycle A hit B h
theorem locate_ok [DecidableEq M] {w r : Nat} {A : Linear M} {h : M}
    {cache : Linear M → Linear M} (same : ∀ a, cache a = a)
    (keep : preserves A h r w) {read : M → Int} (law : Reads w read)
    (B : Nat) (want twice : Bool) :
    First (fun j => j < B ∧ Hit w want (fun i => read (power A i h)) j)
      (locate cache A h read w r B want twice) := by
  have scan (b : Nat) (z : Bool) :
      walk A (fun x => decide (W w ∣ read x) == z) b 0 h =
      direct w z b (fun i => read (power A i h)) := walk_eq A _ h b 0
  cases want with
  | false =>
    simp only [locate,Bool.not_false,ite_true,scan,nonzero_prefix (keep read law)]
    exact direct_correct ..
  | true =>
    let s := phaseStep r twice
    let n := samplesPerPhase w twice
    have pos : 0 < s := by
      have := Nat.two_pow_pos (strideExponent r)
      unfold s phaseStep stride singleStride; split <;> omega
    simp only [locate,Bool.not_true,Bool.false_eq_true,ite_false,binary_ok same,same,cycle_eq,scan]
    split
    · exact direct_correct ..
    split
    · next e =>
      have ok := accepted keep law s n e
      change First _ (fastPhases A (phaseDiff A s) h read n s w B)
      rw [fastPhases_ok law A h n s B ok]
      exact search_correct pos (fun i _ => ok i) true B
    · exact direct_correct ..

def find [DecidableEq M] (D : Linear M) (h : M) (read : M → Int)
    (w r B : Nat) (want : Bool) (twice : Bool := true) :=
  locate id (advance D) h read w r B want twice
theorem find_correct [DecidableEq M] {w r : Nat} {D : Linear M} {h : M} {read : M → Int}
    (_word : WordTorsion M w) (gen : Generated D h r) (law : Reads w read)
    (B : Nat) (want : Bool) (twice : Bool := true) :
    First (fun j => j < B ∧ Hit w want (fun k => read (power (advance D) k h)) j)
      (find D h read w r B want twice) :=
  locate_ok (cache:=id) (fun _ => rfl)
    (fun _ l z _ => zero_from_prefix gen l z _) law B want twice
theorem find_coordinates [DecidableEq M] {w r : Nat} (word : WordTorsion M w)
    (co : Coordinates M w r) (D : Linear M) (h : M) {read : M → Int}
    (law : Reads w read) (B : Nat) (want : Bool) (twice : Bool := true) :
    First (fun j => j < B ∧ Hit w want (fun k => read (power (advance D) k h)) j)
      (find D h read w r B want twice) :=
  locate_ok (cache:=id) (fun _ => rfl) (preserves_of_coord word co _ _) law B want twice

/-- 刻みを倍化するかどうかで答えは変わらない。 -/
theorem phase_agreement [DecidableEq M] {w r : Nat} (word : WordTorsion M w)
    (co : Coordinates M w r) (D : Linear M) (h : M) {read : M → Int}
    (law : Reads w read) (B : Nat) (want : Bool) :
    find D h read w r B want false = find D h read w r B want true :=
  (find_coordinates word co D h law B want false).unique (find_coordinates word co D h law B want true)
end Dyadic.Orbit

-- Words
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]

/-! ## 固定長の語ベクトル
各座標を有限語に保つ。代表元の選択は get にまとめる。
-/
structure Words (w r : Nat) where
  cells : Vector (BitVec w) r
  deriving DecidableEq, Repr

namespace Words
variable {w r : Nat}
def ofFn (f : Fin r → BitVec w) : Words w r := ⟨Vector.ofFn f⟩
def atIndex (x : Words w r) (i : Fin r) := x.cells[i.val]
theorem ext {x y : Words w r} (h : ∀ i, x.atIndex i = y.atIndex i) : x = y := by
  cases x; cases y
  exact congrArg _ (Vector.ext fun i hi => h ⟨i,hi⟩)
@[simp] theorem ofFn_apply (f : Fin r → BitVec w) (i : Fin r) :
    (ofFn f).atIndex i = f i := by simp [atIndex, ofFn]
instance : Zero (Words w r) := ⟨ofFn fun _ => 0⟩
instance : Add (Words w r) := ⟨fun x y => ofFn fun i => x.atIndex i + y.atIndex i⟩
instance : Neg (Words w r) := ⟨fun x => ofFn fun i => -x.atIndex i⟩
instance : Sub (Words w r) := ⟨fun x y => ofFn fun i => x.atIndex i - y.atIndex i⟩
instance : SMul Int (Words w r) := ⟨fun z x => ofFn fun i => z • x.atIndex i⟩
instance : SMul Nat (Words w r) := ⟨fun n x => (n:Int) • x⟩
@[simp] theorem atZero (i : Fin r) : (0 : Words w r).atIndex i = 0 := ofFn_apply _ _
@[simp] theorem atAdd (x y : Words w r) (i) :
    (x+y).atIndex i = x.atIndex i + y.atIndex i := ofFn_apply _ _
@[simp] theorem atNeg (x : Words w r) (i) : (-x).atIndex i = -x.atIndex i := ofFn_apply _ _
@[simp] theorem atSub (x y : Words w r) (i) :
    (x-y).atIndex i = x.atIndex i - y.atIndex i := ofFn_apply _ _
@[simp] theorem atMul (k : Int) (x : Words w r) (i) :
    (k • x).atIndex i = k • x.atIndex i := ofFn_apply _ _

instance : IntModule (Words w r) where
  add_zero x := ext fun i => by simp only [atAdd, atZero, AddCommMonoid.add_zero]
  add_comm x y := ext fun i => by rw [atAdd, atAdd, AddCommMonoid.add_comm]
  add_assoc x y z := ext fun i => by simp only [atAdd, AddCommMonoid.add_assoc]
  neg_add_cancel x := ext fun i => by rw [atAdd, atNeg, atZero, AddCommGroup.neg_add_cancel]
  sub_eq_add_neg x y := ext fun i => by rw [atSub, atAdd, atNeg, AddCommGroup.sub_eq_add_neg]
  zero_zsmul x := ext fun i => by rw [atMul, atZero, IntModule.zero_zsmul]
  one_zsmul x := ext fun i => by rw [atMul, IntModule.one_zsmul]
  add_zsmul k l x := ext fun i => by simp only [atMul, atAdd, IntModule.add_zsmul]
  zsmul_natCast_eq_nsmul _ _ := rfl

def get (i : Nat) (x : Words w r) : Int :=
  if hi : i < r then (x.atIndex ⟨i,hi⟩).toNat else 0
private theorem cast_nat (x : BitVec w) : ((x.toNat : Int) : BitVec w) = x := by
  rw [← BitVec.toNat_inj, BitVec.toNat_intCast]
  have h : (x.toNat : Int) < W w := by
    rw [show W w = ((2^w : Nat) : Int) by simp [W]]; have := x.isLt; omega
  rw [Int.emod_eq_of_lt (by omega) h, Int.toNat_natCast]
private theorem cast_zero (z : Int) : (z : BitVec w) = 0 ↔ W w ∣ z := by
  rw [← BitVec.toNat_inj, BitVec.toNat_intCast, show (0 : BitVec w).toNat = 0 from rfl, Int.dvd_iff_emod_eq_zero]
  have := Int.emod_nonneg z (Int.ne_of_gt (show 0 < W w from Int.pow_pos (by decide)))
  unfold W at *
  omega
theorem word : WordTorsion (Words w r) w := by
  intro x
  apply ext
  intro i
  rw [atMul, atZero]
  rw [Ring.zsmul_eq_intCast_mul, (cast_zero _).mpr (Int.dvd_refl _)]
  exact BitVec.zero_mul
def coordinates : Coordinates (Words w r) w r where
  read := get
  linear i hi x y := by
    simp only [get, dite_eq_left hi]
    rw [← cast_zero (w := w), Ring.intCast_sub, Ring.intCast_sub, cast_nat, cast_nat, cast_nat]
    rw [atSub, AddCommGroup.sub_self]
  detect x all := by
    apply ext
    intro i
    have e := (cast_zero (w := w) _).mpr (all i i.isLt)
    rw [get, dite_eq_left i.isLt, cast_nat] at e
    rw [atZero]; exact e
private theorem mod_scale (wordM : WordTorsion M w) (x : M) {a b : Int}
    (e : (a : BitVec w) = (b : BitVec w)) : a • x = b • x := by
  have z : W w ∣ a-b := (cast_zero _).mp (by rw [Ring.intCast_sub, e, AddCommGroup.sub_self])
  obtain ⟨q,hq⟩ := z
  have zero : a • x - b • x = 0 := by
    rw [← IntModule.sub_zsmul, hq, IntModule.mul_zsmul, W, wordM]
  grind
private theorem combine_add (wordM : WordTorsion M w) (g : Nat → M)
    (x y : Words w r) (n : Nat) (le : n ≤ r) :
    sumM (fun i => get i (x+y) • g i) n =
      sumM (fun i => get i x • g i) n + sumM (fun i => get i y • g i) n := by
  induction n with
  | zero => exact (AddCommMonoid.add_zero _).symm
  | succ n ih =>
    have t : get n (x+y) • g n = (get n x + get n y) • g n := by
      apply mod_scale wordM
      simp only [get, dite_eq_left (show n < r by omega), Ring.intCast_add, cast_nat]
      rw [atAdd]
    rw [sumM, sumM, sumM, ih (by omega), t, IntModule.add_zsmul]
    grind

private theorem combine_mul (wordM : WordTorsion M w) (g : Nat → M) (k : Int)
    (x : Words w r) (n : Nat) (le : n ≤ r) :
    sumM (fun i => get i (k • x) • g i) n = k • sumM (fun i => get i x • g i) n := by
  induction n with
  | zero => exact (IntModule.zsmul_zero _).symm
  | succ n ih =>
    have t : get n (k • x) • g n = (k * get n x) • g n := by
      apply mod_scale wordM
      simp only [get, dite_eq_left (show n < r by omega), Ring.intCast_mul, cast_nat]
      rw [atMul, Ring.zsmul_eq_intCast_mul]
    rw [sumM, sumM, ih (by omega), t, IntModule.mul_zsmul, IntModule.zsmul_add]

def combine (g : Nat → M) (x : Words w r) : M := sumM (fun i => get i x • g i) r

/-- 列を与えて線形写像を作る。 -/
def matrix (g : Nat → Words w r) : Linear (Words w r) where
  apply := combine g
  onZero := by
    have h := combine_mul word g 0 (0 : Words w r) r (Nat.le_refl _)
    rw [IntModule.zero_zsmul, IntModule.zero_zsmul] at h
    exact h
  onAdd x y := combine_add word g x y r (Nat.le_refl _)
  onScale k x := combine_mul word g k x r (Nat.le_refl _)

/-- 通常の遷移行列を列ベクトルで渡す。生成条件、差分の適用判定、次元は内部で扱う。 -/
def transition (a : Fin r → Words w r) := matrix (fun i => if h : i < r then a ⟨i,h⟩ else 0)
private def basis (j : Nat) : Words w r := ofFn fun i => if j = i.val then 1 else 0
/-- 列を使う関数の外で Vector.ofFn を実行する。関数だけを渡すと二乗ごとに再計算が入る。 -/
def fromCols (v : Vector (Words w r) r) (i : Fin r) := v[i.val]
@[simp] private theorem from_ofFn (a : Fin r → Words w r) : fromCols (Vector.ofFn a) = a :=
  funext fun i => by simp [fromCols]
private def columns (f : Words w r → Words w r) (j : Fin r) := f (basis j.val)
private def storeCols (A : Linear (Words w r)) := transition (fromCols (Vector.ofFn (columns A)))
private theorem storeCols_ok (A : Linear (Words w r)) : storeCols A = A := by
  apply lin_ext; intro x
  have decomp : sumM (fun j => get j x • basis j) r = x := by
    apply ext; intro i
    have h (n : Nat) : (sumM (fun j => get j x • (basis j : Words w r)) n).atIndex i =
        if i.val < n then x.atIndex i else 0 := by
      induction n with
      | zero => simp [sumM]
      | succ n ih =>
        rw [sumM,atAdd,ih,atMul,Ring.zsmul_eq_intCast_mul]
        by_cases e : n = i.val
        · subst n; simp [basis,get,i.isLt,cast_nat]
        · simp [basis,e,show i.val < n+1 ↔ i.val<n by omega]
    exact (h r).trans (ite_eq_left i.isLt)
  conv => rhs; rw [← decomp,power_sum_map]
  rw [storeCols,from_ofFn]
  unfold columns transition matrix combine
  dsimp only
  apply sumM_congr
  intro i hi
  simp [hi,A.onScale]

def first (a : Fin r → Words w r) (h : Words w r) (out : Fin r) (B : Nat)
    (want : Bool) (twice : Bool := true) :=
  locate storeCols (transition a) h (get out.val) w r B want twice
theorem first_correct (a : Fin r → Words w r) (h : Words w r) (out : Fin r) (B : Nat)
    (want : Bool) (twice : Bool := true) :
    First (fun i => i < B ∧ ((power (transition a) i h).atIndex out = 0 ↔ want = true))
      (first a h out B want twice) := by
  apply (locate_ok (read:=get out.val) storeCols_ok (preserves_of_coord word coordinates _ _)
    (coordinates.linear out.val out.isLt) B want twice).congr
  intro i
  change (i < B ∧ (W w ∣ get out.val (power (transition a) i h) ↔ _)) ↔ _
  rw [get,dite_eq_left out.isLt,← cast_zero (w:=w),cast_nat]

def jump (a : Fin r → Words w r) (k : Nat) (x : Words w r) : Words w r :=
  binary storeCols (transition a) k x
theorem jump_correct (a : Fin r → Words w r) (k : Nat) (x : Words w r) :
    jump a k x = power (transition a) k x := by rw [jump,binary_ok storeCols_ok]
/-! ### アフィン更新の定数項
末尾に 1 を一つ加える。入力した A, b のまま、更新 x ↦ Ax+b の列を検索する。
-/
def appendWord (x : Words w r) (c : BitVec w) : Words w (r+1) :=
  ofFn fun i => if hi : i.val < r then x.atIndex ⟨i.val,hi⟩ else c
def augment (a : Fin r → Words w r) (b : Words w r) (i : Fin (r+1)) :=
  if hi : i.val < r then appendWord (a ⟨i.val,hi⟩) 0 else appendWord b 1
private theorem append_add (x y : Words w r) (c : BitVec w) :
    appendWord x 0 + appendWord y c = appendWord (x+y) c := by
  apply ext
  intro i
  simp only [atAdd,appendWord,ofFn_apply]
  split <;> simp
private theorem append_mul (k : Int) (x : Words w r) :
    k • appendWord x 0 = appendWord (k • x) 0 := by
  apply ext
  intro i
  simp only [atMul, appendWord, ofFn_apply]
  split
  · rfl
  · exact IntModule.zsmul_zero _

theorem augment_step (a : Fin r → Words w r) (b x : Words w r) :
    transition (augment a b) (appendWord x 1) = appendWord (transition a x+b) 1 := by
  let col := fun (i : Nat) => if h : i < r then a ⟨i,h⟩ else 0
  let cols := fun (i : Nat) => if h : i < r+1 then augment a b ⟨i,h⟩ else 0
  let y := appendWord x 1
  have part (n : Nat) (le : n ≤ r) :
      sumM (fun i => get i y • cols i) n = appendWord (sumM (fun i => get i x • col i) n) 0 := by
    induction n with
    | zero =>
      apply ext
      intro i
      simp [sumM, appendWord]
    | succ n ih =>
      have l : n < r := le
      have e : cols n = appendWord (col n) 0 := by
        simp [col,cols,augment,l,show n < r+1 by omega]
      have f : get n y = get n x := by
        simp [get,y,appendWord,l,show n < r+1 by omega]
      rw [sumM, sumM, ih (by omega),e,f,append_mul,append_add]
  have g : get r y • cols r = appendWord b 1 := by
    have e : cols r = appendWord b 1 := by simp [cols,augment]
    rw [e]
    by_cases pos : 0 < w
    · have one : get r y = 1 := by
        simp [get,y,appendWord,BitVec.ofNat_eq_ofNat,BitVec.toNat_one pos]
      rw [one,IntModule.one_zsmul]
    · have bound : w = 0 := by omega
      subst w
      apply ext
      intro i
      exact Subsingleton.elim _ _
  change sumM (fun i => get i y • cols i) (r+1) = _
  rw [sumM,part r (Nat.le_refl _),g,append_add]
  rfl

/-- f(x) = A x + b の b は f(0)、第 i 列は f(eᵢ) − b。 -/
def affineMatrix (f : Words w r → Words w r) :=
  let b := f 0
  Vector.ofFn (augment (columns fun x => f x - b) b)
theorem affineMatrix_step (f : Words w r → Words w r)
    (law : ∀ x y z (k : Int), f (x + k • (y-z)) = f x + k • (f y - f z)) (x) :
    transition (fromCols (affineMatrix f)) (appendWord x 1) = appendWord (f x) 1 := by
  have sub0 (a : Words w r) : a - 0 = a :=
    (AddCommMonoid.add_zero (a-0)).symm.trans AddCommGroup.sub_add_cancel
  let A : Linear (Words w r) := {
    apply := fun y => f y - f 0
    onZero := by simp [AddCommGroup.sub_self]
    onAdd := by
      intro u v
      have e := law u v 0 1
      rw [sub0,IntModule.one_zsmul,IntModule.one_zsmul] at e; grind
    onScale := by
      intro k u
      have e := law 0 u 0 k
      rw [sub0,AddCommMonoid.zero_add] at e; grind }
  have eq := storeCols_ok A
  rw [storeCols,from_ofFn] at eq
  rw [affineMatrix,from_ofFn,augment_step,eq]
  exact congrArg (fun z => appendWord z 1) (AddCommGroup.sub_add_cancel ..)

def affineState (a : Fin r → Words w r) (b h : Words w r) : Nat → Words w r
  | 0 => h
  | k+1 => transition a (affineState a b h k) + b
def firstAffine (a : Fin r → Words w r) (b h : Words w r) (out : Fin r) (B : Nat) (want : Bool) :=
  first (augment a b) (appendWord h 1) out.castSucc B want
theorem firstAffine_correct (a : Fin r → Words w r) (b h : Words w r) (out : Fin r)
    (B : Nat) (want : Bool) :
    First (fun j => j < B ∧ ((affineState a b h j).atIndex out = 0 ↔ want = true))
      (firstAffine a b h out B want) := by
  apply (first_correct (augment a b) (appendWord h 1) out.castSucc B want).congr
  intro i
  have e : power (transition (augment a b)) i (appendWord h 1) = appendWord (affineState a b h i) 1 := by
    induction i with
    | zero => rfl
    | succ i ih =>
      change transition (augment a b) (power (transition (augment a b)) i (appendWord h 1)) = _
      rw [ih,augment_step,affineState]
  rw [e]
  simp [appendWord,out.isLt]

/-! ### 式からガード直前の状態を求める -/

/-- 先頭でガードを調べる。命中時の課金・停止・作用は元の処理に任せる。 -/
def tick (a : Fin r → Words w r) (out : Fin r) (want : Bool)
    (onHit : Words w r → Tick (Words w r) E Reason) (x : Words w r) :=
  if decide (x.atIndex out = 0) = want then onHit x else .next (transition a x) true []

/-- save でレジスタをプログラムの状態に戻す。分岐先の命令には触れない。 -/
def segment (a : Fin r → Words w r) (out : Fin r) (want : Bool) (save : Words w r → S)
    (n : Nat) (x : Words w r) : Cut S E R :=
  if n = 0 ∨ decide (x.atIndex out = 0) = want then .empty (save x)
  else
    let k := (first a x out n want).getD n
    ⟨save (jump a k x),none,k,k,[]⟩
theorem segment_ok {step : S → Tick S E R} (a : Fin r → Words w r) (out : Fin r)
    (want : Bool) (save : Words w r → S) (n : Nat) (x : Words w r)
    (miss : ∀ j, let y := power (transition a) j x
      decide (y.atIndex out = 0) ≠ want → step (save y) = .next (save (transition a y)) true []) :
    Prefix step n (save x) (segment a out want save n x) := by
  rw [segment]
  split
  · exact Prefix.empty ..
  · simp only [jump_correct]
    let c : Nat → Cut S E R := fun i => ⟨save (power (transition a) i x),none,i,i,[]⟩
    apply (first_correct a x out n want).prefix (save x) c rfl
    intro i hi
    have h : decide ((power (transition a) i x).atIndex out = 0) ≠ want := by
      cases want <;> simp_all
    refine ⟨rfl,?_⟩
    simp [c,continuation,run,miss _ h,Cut.before,Cut.empty]
    rfl

def runUntil (a : Fin r → Words w r) (h : Words w r) (out : Fin r) (B : Nat) (want : Bool)
    (onHit : Words w r → Tick (Words w r) E Reason) :=
  executeWith (tick a out want onHit) B h (segment a out want id)
theorem runUntil_correct (a : Fin r → Words w r) (h : Words w r) (out : Fin r)
    (B : Nat) (want : Bool) (onHit : Words w r → Tick (Words w r) E Reason) :
    runUntil a h out B want onHit = run (tick a out want onHit) B h :=
  executeWith_eq _ _ _ _ fun n x => segment_ok a out want id n x (by intros; simp_all [tick])
end Words
end Dyadic.Orbit

-- Machine
namespace Dyadic
/-! ## レジスタ転送
状態はラベル L と r 個の w ビット語。各ラベルで式を一つ評価し、零かどうかで分岐する。
goto はすべての右辺を更新前の状態で評価する。call には通常の一歩を直接書ける。
-/

namespace Machine
open Lean.Grind Orbit Words
variable {w r : Nat}

inductive Expr (r : Nat) where
  | lit (z : Int)
  | reg (i : Fin r)
  | add (a b : Expr r)
  | scale (c : Int) (a : Expr r)
  | product (a b : Expr r)

namespace Expr
instance (n : Nat) : OfNat (Expr r) n := ⟨lit n⟩
instance : Add (Expr r) := ⟨add⟩
instance : Sub (Expr r) := ⟨fun a b => add a (scale (-1) b)⟩
instance : Mul (Expr r) := ⟨fun a b => match a,b with
  | .lit k,u | u,.lit k => scale k u
  | u,v => product u v⟩
def eval (x : Words w r) : Expr r → BitVec w
  | .lit z => z
  | .reg i => x.atIndex i
  | .add a b => eval x a + eval x b
  | .scale c a => (c:BitVec w) * eval x a
  | .product a b => eval x a * eval x b

/-- 構文から確かめられるアフィン式。定数倍は構築時点で scale になる。 -/
def isAffine : Expr r → Bool
  | .lit _ | .reg _ => true
  | .add a b => isAffine a && isAffine b
  | .scale _ a => isAffine a
  | .product .. => false
private theorem affine (e : Expr r) (ok : e.isAffine) (x y z : Words w r) (k : Int) :
    e.eval (x + k • (y-z)) = e.eval x + k • (e.eval y - e.eval z) := by
  induction e <;> simp_all [isAffine,eval,Ring.zsmul_eq_intCast_mul] <;> grind
end Expr
abbrev Update (r : Nat) := Fin r → Expr r
def assign (u : Update r) (x : Words w r) := ofFn fun i => (u i).eval x

inductive Action (w r : Nat) (L E R : Type) where
  | goto (dest : L) (rhs : Update r)
  | call (f : Words w r → Tick (L × Words w r) E R)
structure Branch (w r : Nat) (L E R : Type) where
  test : Expr r
  zero : Action w r L E R
  nonzero : Action w r L E R
abbrev Program (w r : Nat) (L E R : Type) := L → Branch w r L E R
def ifEq (a b : Expr r) (yes no : Action w r L E R) : Branch w r L E R := ⟨a-b,yes,no⟩

theorem ifEq_test (x : Orbit.Words w r) (a b : Expr r) (yes no : Action w r L E R) :
    (ifEq a b yes no).test.eval x = 0 ↔ a.eval x = b.eval x := by
  change (a.eval x + ((-1 : Int) : BitVec w) * b.eval x = 0) ↔ _
  rw [Ring.intCast_neg,Ring.intCast_one]; grind
def halt (pc : L) (why : R) : Action w r L E R := .call fun x => .stopped (pc,x) why true false []
def always (a : Action w r L E R) : Branch w r L E R := ⟨0,a,a⟩
private def choose (b : Branch w r L E R) (z : Bool) := if z then b.zero else b.nonzero
def step (p : Program w r L E R) (s : L × Words w r) :=
  let b := p s.1
  match choose b (decide (b.test.eval s.2 = 0)) with
  | .goto dest u => Tick.next (dest,assign u s.2) true []
  | .call f => f s.2

/-! ## 同じ枝を反復する
状態 x にガード g(x) と定数 1 を加える。更新後のガードは通常の評価器で読み直す。
-/
variable {L E R : Type}

private def drop (x : Words w (r+1)) : Words w r := ofFn fun i => x.atIndex i.castSucc
@[simp] private theorem drop_append (x : Words w r) (c : BitVec w) : drop (appendWord x c) = x := by
  apply Words.ext; intro i; simp [drop,appendWord]
private def watch (g : Expr r) (x : Words w r) := appendWord x (g.eval x)
private def pack (g : Expr r) (x : Words w r) := appendWord (watch g x) 1
private def update (g : Expr r) (u : Update r) (x : Words w (r+1)) := watch g (assign u (drop x))

private theorem update_affine (g : Expr r) (u : Update r) (hg : g.isAffine)
    (hu : ∀ i, (u i).isAffine) (x y z : Words w (r+1)) (k : Int) :
    update g u (x + k • (y-z)) = update g u x + k • (update g u y - update g u z) := by
  have d : drop (x + k • (y-z)) = drop x + k • (drop y - drop z) := by
    apply Words.ext; intro i; simp [drop]
  have a : assign u (drop (x + k • (y-z))) =
      assign u (drop x) + k • (assign u (drop y) - assign u (drop z)) := by
    rw [d]; apply Words.ext; intro i; simp [assign,Expr.affine _ (hu i)]
  unfold update; rw [a]
  apply Words.ext; intro i
  simp only [watch,appendWord,ofFn_apply,atAdd,atMul,atSub,Expr.affine _ hg]
  split <;> rfl

private theorem advance (g : Expr r) (u : Update r) (hg : g.isAffine)
    (hu : ∀ i, (u i).isAffine) (x : Words w r) :
    transition (fromCols (affineMatrix (update g u))) (pack g x) = pack g (assign u x) := by
  rw [pack,affineMatrix_step _ (update_affine g u hg hu)]
  simp [update,pack,watch]

/-- 追加したガード値と定数座標を捨て、元のレジスタに戻す。 -/
private def rewind (pc : L) (z : Words w (r+1+1)) : L × Words w r := (pc,drop (drop z))

/-- 同じラベルに戻り、式を列にできる場合だけ現在の枝が変わる直前まで進める。
残量が次元以下なら行列を作らず一歩進む。 -/
private def batch [DecidableEq L] (p : Program w r L E R) (n : Nat) (s : L × Words w r) :
    Cut (L × Words w r) E R :=
  let (pc,x) := s
  let b := p pc
  let z := decide (b.test.eval x = 0)
  match choose b z with
  | .call _ => .empty s
  | .goto dest u =>
    if dest = pc ∧ r+2 < n ∧ b.test.isAffine ∧ ∀ i, (u i).isAffine then
      segment (fromCols (affineMatrix (update b.test u))) (Fin.last r).castSucc
        (!z) (rewind pc) n (pack b.test x)
    else .empty s

private theorem batch_ok [DecidableEq L] (p : Program w r L E R) (n : Nat) (s : L × Words w r) :
    Prefix (step p) n s (batch p n s) := by
  obtain ⟨pc,x⟩ := s
  simp only [batch]
  split
  · exact Prefix.empty ..
  · next dest u arm =>
    split
    · next yes =>
      obtain ⟨rfl,_,hg,hu⟩ := yes
      let g := (p dest).test
      let a := fromCols (affineMatrix (w:=w) (update g u))
      have save (y : Words w r) : rewind dest (pack g y) = (dest,y) := by
        simp [rewind,pack,watch]
      have nextStep := advance (w:=w) g u hg hu
      have reach (j) : ∃ y, power (transition a) j (pack g x) = pack g y := by
        induction j with
        | zero => exact ⟨x,rfl⟩
        | succ j ih =>
          obtain ⟨y,ey⟩ := ih
          exact ⟨_,(congrArg (transition a).apply ey).trans (nextStep y)⟩
      rw [← save x]
      apply segment_ok (step:=step p) a _ _ (rewind dest) n (pack g x)
      intro j
      obtain ⟨y,ey⟩ := reach j
      rw [ey]
      dsimp only
      rw [nextStep,save,save]
      have read : (pack g y).atIndex (Fin.last r).castSucc = g.eval y := by
        simp [pack,watch,appendWord]
      rw [read]
      intro no
      have cond : decide (g.eval y = 0) = decide ((p dest).test.eval x = 0) := by grind
      simp only [step]; rw [cond,arm]
    · exact Prefix.empty ..

/-- 同じプログラムで行列による反復、省略できる周期、通常の一歩を自動選択する。 -/
def runFast [DecidableEq L] (p : Program w r L E R) (B : Nat) (x : L × Words w r) :=
  executeWith (step p) B x (batch p)
theorem runFast_eq [DecidableEq L] (p : Program w r L E R) (B : Nat) (x : L × Words w r) :
    runFast p B x = run (step p) B x := executeWith_eq _ _ _ _ (batch_ok p)
end Machine
end Dyadic

-- Budget
namespace Dyadic
/-! ## 次数で課金する処理の総量
Plan のリストは訪問した正の次数を先行順に並べたもの。片枝は次数が
下がったときに記録する。格納木の高さや零の葉はこの課金に含まない。
-/
namespace Budget

inductive Plan : Nat → List Nat → Prop
  | leaf {m} : 0<m → Plan m [m]
  | single {m a xs} : a<m → Plan a xs → Plan m (m::xs)
  | fork {m a b xs ys} : a+b≤m → Plan a xs → Plan b ys → Plan m (m::(xs++ys))
theorem pos {m xs} (t : Plan m xs) : 0<m := by induction t <;> omega
def hits (q : Nat) : List Nat → Nat
  | [] => 0
  | m::xs => (if q ∣ m then 1 else 0) + hits q xs
theorem count_bound {m xs} (t : Plan m xs) (q : Nat) (pq : 0<q) : hits q xs ≤ 2*(m/q)-1 := by
  have strict {a d : Nat} (lt : a<d) (dvd : q ∣ d) : a/q<d/q :=
    (Nat.div_lt_iff_lt_mul pq).mpr (by rwa [Nat.div_mul_cancel dvd])
  have app (l r : List Nat) : hits q (l++r) = hits q l + hits q r := by
    induction l <;> simp_all only [List.nil_append, List.cons_append,hits,Nat.zero_add,Nat.add_assoc]
  induction t with
  | @leaf m pm =>
    rw [hits,hits]
    split
    · next h => have z := strict pm h; rw [Nat.zero_div] at z; omega
    · omega
  | @single m a xs lt _ ih =>
    have le : a/q ≤ m/q := Nat.div_le_div_right (Nat.le_of_lt lt)
    rw [hits]
    split
    · next h => have := strict lt h; omega
    · omega
  | @fork m a b xs ys le l r ih jh =>
    have pa := pos l
    have pb := pos r
    have all : a/q+b/q ≤ m/q := by
      rw [Nat.le_div_iff_mul_le pq,Nat.add_mul]
      exact Nat.le_trans (Nat.add_le_add (Nat.div_mul_le_self ..) (Nat.div_mul_le_self ..)) le
    rw [hits,app]
    split
    · next h =>
      have := strict (show a<m by omega) h
      have := strict (show b<m by omega) h
      omega
    · omega

def cost (l : Nat) : List Nat → Nat
  | [] => 0
  | m::xs => valuation l m + cost l xs
private theorem layer (l : Nat) (xs : List Nat) :
    cost (l+1) xs = cost l xs + hits (2^(l+1)) xs := by
  induction xs with
  | nil => rfl
  | cons m xs ih =>
    rw [cost,cost,hits,ih]
    have e : l+1 ≤ valuation (l+1) m ↔ 2^(l+1) ∣ m := by
      rw [valuation_iff,and_iff_right (Nat.le_refl _), W, ← Int.ofNat_dvd (m:=2^(l+1)), Int.natCast_pow]
      rfl
    have f : valuation l m = min l (valuation (l+1) m) := by
      unfold valuation; split <;> omega
    rw [f]
    have le := ((valuation_iff (l+1) _ m).mp (Nat.le_refl _)).1
    split <;> omega

private def floors (d : Nat) : Nat → Nat
  | 0 => 0
  | l+1 => floors d l + d/2^(l+1)
private theorem floors_le (l d : Nat) : floors d l ≤ loss d := by
  have shift (a n : Nat) : floors a (n+1) = a/2 + floors (a/2) n := by
    induction n with
    | zero => simp [floors]
    | succ n ih =>
      rw [floors,ih,floors,Nat.div_div_eq_div_mul,Nat.pow_succ, Nat.mul_comm _ 2,
        Nat.add_assoc]
  induction l generalizing d with
  | zero => exact Nat.zero_le _
  | succ l ih =>
    rw [shift,loss]
    split
    · next h => subst d; simpa only [Nat.zero_div,Nat.zero_add,show loss 0 = 0 by rw [loss]; rfl] using ih 0
    · exact Nat.add_le_add_left (ih _) _

def work (d : Nat) (xs : List Nat) := cost d.log2 xs
def popcount (d : Nat) := d-loss d
theorem valuation_budget {d xs} (t : Plan d xs) : work d xs + d.log2 ≤ 2*loss d := by
  have aux (l : Nat) (le : l ≤ d.log2) : cost l xs + l ≤ 2*floors d l := by
    induction l with
    | zero =>
      have z (ys : List Nat) : cost 0 ys = 0 := by
        induction ys <;> simp_all [cost, valuation]
      simp [z,floors]
    | succ l ih =>
      have big := (Nat.le_log2 (Nat.ne_of_gt (pos t))).mp le
      have h : 1 ≤ d/2^(l+1) := (Nat.le_div_iff_mul_le (Nat.two_pow_pos _)).mpr (by simpa)
      have := count_bound t _ (Nat.two_pow_pos (l+1))
      rw [layer,floors]
      have := ih (by omega)
      omega
  exact Nat.le_trans (aux _ (Nat.le_refl _)) (Nat.mul_le_mul_left _ (floors_le ..))

theorem charged_nodes_upper {d xs} (t : Plan d xs) :
    xs.length + work d xs ≤ 4*d - 2*popcount d - d.log2 - 1 := by
  have one (ys : List Nat) : hits 1 ys = ys.length := by
    induction ys <;> simp_all [hits,Nat.add_comm]
  have h := count_bound t 1 (by decide)
  rw [one,Nat.div_one] at h
  have := valuation_budget t
  have := loss_le d
  have := pos t
  unfold popcount
  omega

theorem forest_budget (ps : List (Nat × Nat)) (ok : ∀ p ∈ ps, p.2+1 ≤ 2*p.1) :
    (ps.map Prod.snd).sum + ps.length ≤ 2*(ps.map Prod.fst).sum := by
  induction ps with
  | nil => decide
  | cons p ps ih =>
    obtain ⟨h,t⟩ := List.forall_mem_cons.mp ok
    simp only [List.map_cons,List.sum_cons,List.length_cons]
    have := ih t
    omega
end Budget
end Dyadic

-- Cubic
namespace Dyadic
/-! ## 三次式を全入力で簡約できる条件
Newton の四係数を定数ベクトルと入力座標ごとの列で表す。
定数と各列の合同条件だけで、全状態に対する判定を行える。
-/
namespace Cubic
structure Four where
  a : Int
  b : Int
  c : Int
  d : Int
  deriving Repr, DecidableEq
def Four.list (p : Four) := [p.a,p.b,p.c,p.d]
def mix (u : Int) (p q : Four) : Four := ⟨u*p.a+q.a,u*p.b+q.b,u*p.c+q.c,u*p.d+q.d⟩
def powers (p : Four) : Four := ⟨6*p.a,6*p.b-3*p.c+2*p.d,3*p.c-3*p.d,p.d⟩
theorem powers_ok (p : Four) : (powers p).list = numerator p.list := by
  simp only [powers, Four.list, numerator,clearFrom,push]
  simp
  grind
def gate (t : Nat) (v : Int) (p : Four) : Bool :=
  decide (W t ∣ p.a ∧ W t ∣ p.b ∧ W (t+1) ∣ p.c-v ∧ W (t+1) ∣ p.d)
def word (w : Nat) (p : Four) : Four := ⟨p.a%W w,p.b%W w,p.c%W w,p.d%W w⟩
theorem gate_word {t w : Nat} (lt : t<w) (v : Int) (p : Four) :
    gate t v (word w p) = gate t v p := by
  have e : W (t+1) ∣ (p.c%W w-v) - (p.c-v) := by
    apply weaken lt
    exact ⟨-(p.c/W w), by rw [Int.mul_neg]; have := Int.emod_add_mul_ediv p.c (W w);omega⟩
  rw [Bool.eq_iff_iff]
  simp only [gate,word,decide_eq_true_eq,mod_preserves lt,mod_preserves (Nat.le_of_lt lt),shadow e]
def atInput (base : Four) : List Four → List Int → Four
  | [], _ | _, [] => base
  | p::ps, u::us => mix u p (atInput base ps us)
def certify (w t : Nat) (base : Four) (cols : List Four) :=
  gate t (W t) (word w (powers base)) &&
    cols.all (fun p => gate t 0 (word w (powers p)))
theorem certify_iff {w t : Nat} (lt : t<w) (base : Four) (cols : List Four) :
    certify w t base cols = true ↔
      ∀ x, gate t (W t) (powers (atInput base cols x)) = true := by
  have linear (u : Int) (p q : Four) : powers (mix u p q) = mix u (powers p) (powers q) := by
    simp only [powers,mix]; grind
  have add (p q : Four) (u : Int) (a : gate t 0 p = true) (b : gate t (W t) q = true) :
      gate t (W t) (mix u p q) = true := by
    simp only [gate,decide_eq_true_eq] at *
    simp only [mix,Int.sub_zero] at *
    rw [Int.add_sub_assoc]
    exact ⟨Int.dvd_add (Int.dvd_mul_of_dvd_right a.1) b.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.1) b.2.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.2.1) b.2.2.1,
      Int.dvd_add (Int.dvd_mul_of_dvd_right a.2.2.2) b.2.2.2⟩
  simp only [certify,Bool.and_eq_true,List.all_eq_true,gate_word lt]
  induction cols with
  | nil => simp [atInput]
  | cons p ps ih =>
    rw [List.forall_mem_cons]
    constructor
    · rintro ⟨b,h,a⟩ x
      cases x with
      | nil => exact b
      | cons u us => rw [atInput,linear]; exact add _ _ _ h (ih.mp ⟨b,a⟩ us)
    · intro all
      have prev := ih.mpr fun x => by
        have z := all (0::x)
        rw [atInput,linear] at z
        simpa [mix] using z
      refine ⟨prev.1,?_,prev.2⟩
      have one := all [1]
      have b := prev.1
      rw [atInput,show atInput base ps [] = base by cases ps <;> rfl,linear] at one
      simp only [gate,decide_eq_true_eq] at *
      simp only [mix,Int.one_mul,Int.sub_zero,Int.add_sub_assoc] at *
      exact ⟨by simpa using Int.dvd_sub one.1 b.1,
        by simpa using Int.dvd_sub one.2.1 b.2.1,
        by simpa using Int.dvd_sub one.2.2.1 b.2.2.1,
        by simpa using Int.dvd_sub one.2.2.2 b.2.2.2⟩

theorem normalized {t : Nat} {p : Four} (h : gate t (W t) p = true) :
    let q := divide t p.list
    (∀ x, eval p.list x = W t * eval q x) ∧
      (p.c / W t)%2 = 1 ∧ (p.d / W t)%2 = 0 := by
  obtain ⟨a,b,c,d⟩ := of_decide_eq_true h
  obtain ⟨u,hu⟩ := c
  obtain ⟨v,hv⟩ := d
  rw [show W (t+1) = W t * 2 from Int.pow_succ .., Int.mul_assoc] at hu hv
  have e : p.c = W t * (1+2*u) := by rw [Int.mul_add,Int.mul_one]; omega
  have all : ∀ z ∈ p.list, W t ∣ z := by
    simp only [Four.list,List.forall_mem_cons]
    exact ⟨a,b,⟨_,e⟩,⟨_,hv⟩,by simp⟩
  refine ⟨eval_divide all,?_⟩
  rw [e,hv,Int.mul_ediv_cancel_left _ (pow_ne t),Int.mul_ediv_cancel_left _ (pow_ne t)]
  omega
end Cubic
end Dyadic

-- Guards
namespace Dyadic
/-! ## 複数のガード -/

/-- 同じ根集合を複数の読み出し位置で共有する。pos は 1 周内の位置。 -/
structure Guard (span : Nat) where
  shift : Int
  pos : Fin span
def directShifted {span : Nat} (cs : List Coset) (gs : List (Guard span)) (B : Nat) :=
  clip B (select (fun g => (nextRoot cs g.shift).map (fun j => j*span+g.pos.val)) gs)
theorem directShifted_correct {k n span : Nat} (le : k ≤ n) (p : Poly)
    (gs : List (Guard span)) (B : Nat) :
    First (fun i => i < B ∧ ∃ g ∈ gs, ∃ j : Nat,
      i = j*span + g.pos.val ∧ W k ∣ eval p (g.shift + j))
      (directShifted ((build n p).classes k) gs B) := by
  apply First.bounded
  apply First.select_ok
  intro g _
  exact (nextRoot_correct le p g.shift).map _ (fun _ _ h =>
    Nat.add_le_add_right (Nat.mul_le_mul_right span h) _)

/-! ### ガードを巡回順に並べて検索する
周回内の位置を含む一つの整数に変換する。境界以上の最小要素を探し、
末尾を越えた場合は先頭に戻る。重複・負のずれ・端数の予算も同じ規則で扱う。
-/

namespace GuardIndex
private def lower (a : Array Int) (x : Int) : Nat → Nat → Nat → Nat
  | 0, lo, _ => lo
  | n+1, lo, hi =>
    if lo < hi then
      let mid := (lo+hi)/2
      if a[mid]?.getD 0 < x then lower a x n (mid+1) hi else lower a x n lo mid
    else lo
private def Ordered (a : Array Int) : Prop :=
  ∀ i j (l : i < a.size) (r : j < a.size), i < j → a[i] ≤ a[j]
private theorem lower_ok {a : Array Int} (order : Ordered a) (x : Int)
    (n lo hi : Nat) (fuel : hi-lo ≤ n) (bounds : lo ≤ hi) (limit : hi ≤ a.size)
    (left : ∀ i (h : i < a.size), i < lo → a[i] < x)
    (right : ∀ i (h : i < a.size), hi ≤ i → x ≤ a[i]) :
    let k := lower a x n lo hi
    k ≤ a.size ∧ ∀ i (h : i < a.size), k ≤ i ↔ x ≤ a[i] := by
  have done (lo hi : Nat) (limit : hi ≤ a.size)
      (left : ∀ i (h : i < a.size), i < lo → a[i] < x)
      (right : ∀ i (h : i < a.size), hi ≤ i → x ≤ a[i]) (e : lo = hi) :
      lo ≤ a.size ∧ ∀ i (h : i < a.size), lo ≤ i ↔ x ≤ a[i] := by
    refine ⟨by omega, fun i h => ⟨fun le => right i h (by omega), fun yes => ?_⟩⟩
    by_cases lt : i < lo
    · have := left i h lt; omega
    · omega
  induction n generalizing lo hi with
  | zero => exact done lo hi limit left right (by omega)
  | succ n ih =>
    rw [lower]
    split
    · next more =>
      let m := (lo+hi)/2
      have low : lo ≤ m := by unfold m; omega
      have high : m < hi := by unfold m; omega
      have valid : m < a.size := by omega
      simp only [show (lo+hi)/2 = m from rfl, Array.getElem?_eq_getElem valid, Option.getD_some]
      split
      · next under =>
        refine ih (m+1) hi (by omega) (by omega) limit ?_ right
        intro i h lt
        rcases Nat.lt_or_eq_of_le (show i ≤ m by omega) with l | e
        · exact Int.lt_of_le_of_lt (order i m h valid l) under
        · subst i; exact under
      · next above =>
        apply ih lo m (by omega) low (by omega) left
        intro i h le
        rcases Nat.lt_or_eq_of_le le with l | e
        · exact Int.le_trans (Int.le_of_not_gt above) (order m i valid h l)
        · subst i; omega
    · exact done lo hi limit left right (by omega)

private def distance (m x a : Int) := ((a-x) % m).toNat
private theorem distance_eq {m x a : Int} (hx : 0 ≤ x ∧ x < m) (ha : 0 ≤ a ∧ a < m) :
    (distance m x a : Int) = if x ≤ a then a-x else a-x+m := by
  unfold distance
  split
  · rw [Int.emod_eq_of_lt (by omega) (by omega), Int.toNat_of_nonneg (by omega)]
  · rw [← Int.add_emod_right (a-x) m, Int.emod_eq_of_lt (by omega) (by omega),
        Int.toNat_of_nonneg (by omega)]

def lookup (m x : Int) (a : Array Int) : Option Nat :=
  let k := lower a x a.size 0 a.size
  a[if k < a.size then k else 0]?.map (distance m x)
private theorem lookup_ok {m x : Int} {a : Array Int} (hx : 0 ≤ x ∧ x < m)
    (order : Ordered a) (range : ∀ v ∈ a.toList, 0 ≤ v ∧ v < m) :
    First (fun i => ∃ v ∈ a.toList, i = distance m x v) (lookup m x a) := by
  by_cases empty : a.size = 0
  · have h : a = #[] := by simpa using empty
    subst a
    constructor <;> simp [lookup, lower]
  let k := lower a x a.size 0 a.size
  let j := if k < a.size then k else 0
  have valid : j < a.size := by unfold j; split <;> omega
  have cut : ∀ i (h : i < a.size), k ≤ i ↔ x ≤ a[i] :=
    (lower_ok order x a.size 0 a.size (by omega) (by omega) (by omega)
      (by intros; omega) (by intros; omega)).2
  have row (i : Nat) (h : i < a.size) := range _ (Array.getElem_mem_toList h)
  change First _ (a[j]?.map _)
  rw [Array.getElem?_eq_getElem valid, Option.map_some]
  constructor
  · intro i he
    cases he
    exact ⟨_, Array.getElem_mem_toList valid, rfl⟩
  · rintro _ ⟨v, hv, rfl⟩
    obtain ⟨i, hi, he⟩ := List.getElem_of_mem hv
    have vi : i < a.size := by simpa using hi
    rw [Array.getElem_toList] at he
    subst v
    refine ⟨_, rfl, ?_⟩
    have rj := row j valid
    have ri := row i vi
    have a1 := distance_eq hx (row j valid)
    have a2 := distance_eq hx (row i vi)
    have lj := cut j valid
    have li := cut i vi
    have eq : (k < a.size ∧ j = k) ∨ (a.size ≤ k ∧ j = 0) := by
      unfold j; split <;> omega
    rcases Nat.lt_trichotomy j i with lt | same | gt
    · have := order _ _ valid vi lt
      split at a1 <;> split at a2 <;> omega
    · subst i; exact Nat.le_refl _
    · have := order _ _ vi valid gt
      split at a1 <;> split at a2 <;> omega
variable {span : Nat}

private def key (off : Int) (b : Nat) (g : Guard span) :=
  (off-g.shift) % W b * (span : Int) + g.pos.val
def table (off : Int) (b : Nat) (gs : List (Guard span)) :=
  ((gs.map (key off b)).mergeSort (fun a b => decide (a ≤ b))).toArray
private theorem table_mem {off : Int} {b : Nat} {gs : List (Guard span)} {v : Int} :
    v ∈ (table off b gs).toList ↔ ∃ g ∈ gs, key off b g = v := by simp [table]
private theorem ordered (off : Int) (b : Nat) (gs : List (Guard span)) :
    Ordered (table off b gs) := by
  have p := List.pairwise_mergeSort (le := fun a b : Int => decide (a ≤ b))
    (by simp; intros; omega) (by simp; intros; omega) (gs.map (key off b))
  simp only [decide_eq_true_eq] at p
  unfold Ordered table
  simpa using List.pairwise_iff_getElem.mp p
private theorem key_range (off : Int) (b : Nat) (g : Guard span) :
    0 ≤ key off b g ∧ key off b g < W b * (span : Int) := by
  have pos : 0 < W b := Int.pow_pos (by decide)
  have h := Int.emod_nonneg (off - g.shift) (Int.ne_of_gt pos)
  have le := Int.emod_lt_of_pos (off - g.shift) pos
  have a := Int.mul_nonneg h (Int.natCast_nonneg span)
  have z := Int.mul_le_mul_of_nonneg_right (show (off-g.shift) % W b + 1 ≤ W b by omega)
    (Int.natCast_nonneg span)
  rw [Int.add_mul, Int.one_mul] at z
  unfold key
  have := g.pos.isLt
  omega
private def target (off : Int) (c : Coset) (span : Nat) :=
  ((off-c.base) * (span : Int)) % (W c.bits * span)
private theorem rank (off : Int) (c : Coset) (g : Guard span) :
    distance (W c.bits * span) (target off c span) (key off c.bits g) =
      c.delay g.shift * span + g.pos.val := by
  let w := W c.bits
  let s : Int := span
  have r := key_range off c.bits g
  have h := key_range c.base c.bits g
  have eq : key off c.bits g - (off-c.base)*s =
      key c.base c.bits g + (w*s)*((c.base-g.shift)/w - (off-g.shift)/w) := by
    have e := Int.emod_add_mul_ediv (off-g.shift) w
    have f := Int.emod_add_mul_ediv (c.base-g.shift) w
    unfold key
    change (off-g.shift)%w*s+_ - _ = (c.base-g.shift)%w*s+_ + _
    grind
  have pos : 0 < w := Int.pow_pos (by decide)
  have nn := Int.emod_nonneg (c.base-g.shift) (Int.ne_of_gt pos)
  unfold distance target
  rw [← Int.emod_eq_of_lt r.1 r.2, ← Int.sub_emod, eq, Int.add_mul_emod_self_left,
      Int.emod_eq_of_lt h.1 h.2]
  unfold key Coset.delay
  rw [Int.toNat_add (Int.mul_nonneg nn (Int.natCast_nonneg span)) (Int.natCast_nonneg _)]
  rw [Int.toNat_mul nn (Int.natCast_nonneg span)]
  simp [w]

private def matchAt (gs : List (Guard span)) (c : Coset) (i : Nat) : Prop :=
  ∃ g ∈ gs, ∃ j : Nat, i = j*span + g.pos.val ∧ c.Contains (g.shift+j)
def probe (off : Int) (span : Nat) (c : Coset) (a : Array Int) :=
  lookup (W c.bits * span) (target off c span) a
theorem probe_correct (off : Int) (gs : List (Guard span)) (c : Coset) :
    First (fun i => ∃ g ∈ gs, ∃ j : Nat, i = j*span + g.pos.val ∧ c.Contains (g.shift+j))
      (probe off span c (table off c.bits gs)) := by
  by_cases zero : span = 0
  · subst span
    cases gs with
    | nil => constructor <;> simp [probe, lookup, table, lower]
    | cons g _ => exact Fin.elim0 g.pos
  have m : 0 < W c.bits * (span : Int) := Int.mul_pos (Int.pow_pos (by decide)) (by omega)
  have q := lookup_ok (x := target off c span)
    ⟨Int.emod_nonneg _ (Int.ne_of_gt m), Int.emod_lt_of_pos _ m⟩
    (ordered off c.bits gs) (by
      intro v hv
      obtain ⟨g, _, rfl⟩ := table_mem.mp hv
      exact key_range ..)
  constructor
  · intro i hi
    obtain ⟨v, hv, rfl⟩ := q.sound _ hi
    obtain ⟨g, hg, rfl⟩ := table_mem.mp hv
    exact ⟨g, hg, _, rank off c g, (c.delay_first g.shift).sound _ rfl⟩
  · rintro _ ⟨g, hg, j, rfl, hit⟩
    obtain ⟨d, hd, le⟩ := (c.delay_first g.shift).least j hit
    cases hd
    obtain ⟨k, hk, lk⟩ := q.least _ ⟨_, table_mem.mpr ⟨g, hg, rfl⟩, (rank off c g).symm⟩
    exact ⟨k, hk, Nat.le_trans lk (Nat.add_le_add_right (Nat.mul_le_mul_right span le) _)⟩

/-- 全ガードが一周に収まる幅では、それ以上の幅でも索引が同じ。 -/
private def extent (gs : List (Guard span)) := gs.foldl (fun z g => max z g.shift.natAbs) 0
private theorem covers (gs : List (Guard span)) (g : Guard span) (hg : g ∈ gs) :
    g.shift.natAbs ≤ extent gs := by
  suffices ∀ n, max n g.shift.natAbs ≤ gs.foldl (fun z h => max z h.shift.natAbs) n by
    simpa [extent] using this 0
  have above (xs : List (Guard span)) (n : Nat) :
      n ≤ xs.foldl (fun z h => max z h.shift.natAbs) n := by
    induction xs generalizing n with
    | nil => exact Nat.le_refl _
    | cons h t ih => exact Nat.le_trans (Nat.le_max_left ..) (ih _)
  induction gs with
  | nil => simp at hg
  | cons h t ih =>
    intro n
    rw [List.foldl_cons]
    rcases List.mem_cons.mp hg with rfl | mem
    · exact above t _
    · exact Nat.le_trans (by omega) (ih mem (max n h.shift.natAbs))

private def cap (e : Nat) := (2*e).log2 + 1
private theorem reuse (gs : List (Guard span)) (b : Nat) :
    table (extent gs) (min b (cap (extent gs))) gs = table (extent gs) b gs := by
  by_cases small : b ≤ cap (extent gs)
  · rw [Nat.min_eq_left small]
  rw [Nat.min_eq_right (by omega : cap (extent gs) ≤ b)]
  unfold table
  congr 2
  apply List.map_congr_left
  intro g hg
  have exactKey (n : Nat) (hn : cap (extent gs) ≤ n) :
      ((extent gs : Int)-g.shift) % W n = (extent gs : Int)-g.shift := by
    have := covers gs g hg
    have big := Nat.lt_of_lt_of_le (Nat.lt_log2_self (n := 2*extent gs))
      (Nat.pow_le_pow_right (by decide) hn)
    have e : W n = ((2^n : Nat) : Int) := by simp [W]
    rw [e]
    exact Int.emod_eq_of_lt (by omega) (by omega)
  unfold key
  rw [exactKey _ (Nat.le_refl _), exactKey b (by omega)]

/-- 同じ幅の続く間だけ配列を一つ保持する。 -/
private def go (gs : List (Guard span)) (e : Nat) :
    List Coset → Option Nat → Array Int → Option Nat
  | [], _, _ => none
  | c :: cs, prev, rows =>
    let b := min c.bits (cap e)
    let a := if prev = some b then rows else table e b gs
    earlier (probe e span c a) (go gs e cs (some b) a)
private theorem go_ok (gs : List (Guard span)) (cs : List Coset) (prev : Option Nat)
    (rows : Array Int) (ok : ∀ b, prev = some b → rows = table (extent gs) b gs) :
    First (fun i => ∃ c ∈ cs, matchAt gs c i) (go gs (extent gs) cs prev rows) := by
  induction cs generalizing prev rows with
  | nil => constructor <;> simp [go]
  | cons c cs ih =>
    let e := extent gs
    let b := min c.bits (cap e)
    have here : First (matchAt gs c) (probe e span c (table e b gs)) := by
      unfold b e
      rw [reuse]
      exact probe_correct ..
    have rest := ih (some b) (table e b gs) (fun i hi => by cases hi; rfl)
    have same : (if prev = some b then rows else table e b gs) = table e b gs := by
      split
      · exact ok _ (by assumption)
      · rfl
    rw [go]
    dsimp only
    rw [same]
    apply (here.union rest).congr
    intro i
    simp [or_and_right, exists_or]

private def sorted (cs : List Coset) := cs.mergeSort (fun a b => decide (a.bits ≤ b.bits))
def indexed (cs : List Coset) (gs : List (Guard span)) (B : Nat) :=
  clip B (go gs (extent gs) (sorted cs) none #[])
private theorem result {k n : Nat} (le : k ≤ n) (p : Poly) (gs : List (Guard span)) (B : Nat)
    (cs : List Coset) (mem : ∀ c, c ∈ cs ↔ c ∈ (build n p).classes k) :
    First (fun i => i < B ∧ ∃ g ∈ gs, ∃ j : Nat,
      i = j*span + g.pos.val ∧ W k ∣ eval p (g.shift + j))
      (clip B (go gs (extent gs) cs none #[])) := by
  apply First.bounded
  apply (go_ok gs cs none #[] (by simp)).congr
  have hit_iff (x : Int) : (∃ c ∈ (build n p).classes k, c.Contains x) ↔ W k ∣ eval p x := by
    rw [Tree.classes_correct, build_correct, and_iff_right le]
  intro i
  constructor
  · rintro ⟨c, hc, g, hg, j, rfl, h⟩
    refine ⟨g, hg, j, rfl, ?_⟩
    rw [← hit_iff]
    exact ⟨c, (mem c).mp hc, h⟩
  · rintro ⟨g, hg, j, rfl, h⟩
    rw [← hit_iff] at h
    obtain ⟨c, hc, hit⟩ := h
    exact ⟨c, (mem c).mpr hc, g, hg, j, rfl, hit⟩

theorem indexed_correct {k n : Nat} (le : k ≤ n) (p : Poly) (gs : List (Guard span)) (B : Nat) :
    First (fun i => i < B ∧ ∃ g ∈ gs, ∃ j : Nat,
      i = j*span + g.pos.val ∧ W k ∣ eval p (g.shift + j))
      (indexed ((build n p).classes k) gs B) := result le p gs B _ (by simp [sorted])
private def changes (e : Nat) : List Coset → Option Nat → Nat → Nat
  | [], _, n => n
  | c :: cs, prev, n =>
    let b := min c.bits (cap e)
    changes e cs (some b) (if prev = some b then n else n+1)
end GuardIndex

open GuardIndex in
/-- 少数なら直接比較する。索引は、構築と問い合わせの見積りが小さい時だけ使う。 -/
def firstShifted {span : Nat} (cs : List Coset) (gs : List (Guard span)) (B : Nat) :=
  if B = 0 then none else
  let C := cs.length
  let G := gs.length
  if G ≤ C.log2+1 ∨ C ≤ G.log2+1 then directShifted cs gs B else
  let rows := sorted cs
  let e := extent gs
  let D := changes e rows none 0
  if (G*D + C) * (G.log2+1) ≤ C*G then
    clip B (go gs e rows none #[])
  else directShifted cs gs B

open GuardIndex in
theorem firstShifted_correct {k n span : Nat} (le : k ≤ n) (p : Poly)
    (gs : List (Guard span)) (B : Nat) :
    First (fun i => i < B ∧ ∃ g ∈ gs, ∃ j : Nat,
      i = j*span + g.pos.val ∧ W k ∣ eval p (g.shift + j))
      (firstShifted ((build n p).classes k) gs B) := by
  have slow := directShifted_correct le p gs B
  have fast := indexed_correct le p gs B
  unfold firstShifted
  split
  · next h => subst B; constructor <;> simp
  · dsimp only
    split
    · exact slow
    · split
      · exact fast
      · exact slow
end Dyadic

-- Degree
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]
/-! ## 分母を払った多項式の実効次数
全係数に共通な 2^k を割ったあと、上限を越す項はすべて偶数になる。
最小位数を持つ係数を選ぶ代わりに、任意の共通因子 k で示す。
-/
def cutoff (r : Nat) := r-2+r.log2
private theorem bits (j : Nat) : 2^(j-loss j) ≤ j+1 ∧ (0 < j → loss j < j) := by
  induction j using Nat.strongRecOn with
  | ind j ih =>
    by_cases zero : j = 0
    · subst j; rw [loss]; decide
    have a := ih (j/2) (by omega)
    have b := loss_le (j/2)
    rw [loss, ite_eq_right zero]
    by_cases even : j%2 = 0
    · rw [show j-(j/2+loss (j/2)) = j/2-loss (j/2) by omega]
      omega
    · rw [show j-(j/2+loss (j/2)) = j/2-loss (j/2)+1 by omega, Nat.pow_succ]
      omega

private theorem gap {r i j : Nat} (low : j < r) (high : cutoff r < i) :
    j < i ∧ 2*j-loss j < 2*i-loss i := by
  have l := (Nat.le_log2 (n := r) (by omega)).mpr (Nat.le_trans (bits j).1 low)
  have p := (bits i).2 (by omega)
  have g : r < 2 ∨ 1 ≤ r.log2 := by
    by_cases h : r < 2
    · exact Or.inl h
    · exact Or.inr ((Nat.le_log2 (by omega)).mpr (by omega))
  have := loss_le j
  unfold cutoff at high
  omega

private def digit (d k i : Nat) (a : Int) := W (k+loss i-loss d) ∣ a
private theorem digit_iff {i d m : Nat} (h : fac i * m = fac d) (a : Int) (k : Nat) :
    digit d k i a ↔ W k ∣ (m : Int)*a := by
  obtain ⟨u,hu,eq⟩ := factorial_odd_part d
  have e : (fac d : Int) * a = W (loss d) * ((u : Int)*a) := by
    rw [eq, Int.natCast_mul, Int.natCast_pow, Int.mul_assoc]; rfl
  rw [← clear_iff k i, ← Int.mul_assoc, ← Int.natCast_mul, h, e, factor_shift,
    odd_cancel (by omega : (u : Int)%2 = 1), Nat.add_comm (loss i)]
  rfl
private def allDiv (k : Nat) (p : Poly) := ∀ a ∈ p, W k ∣ a
private theorem push_iff (a c : Int) (p : Poly) (k : Nat) :
    allDiv k (push a 1 c p) ↔ W k ∣ c ∧ allDiv k p := by
  induction p generalizing c with
  | nil => simp [push, allDiv]
  | cons b p ih =>
    rw [push, Int.one_mul]
    change (∀ x ∈ _ :: _, W k ∣ x) ↔ W k ∣ c ∧ (∀ x ∈ b :: p, W k ∣ x)
    rw [List.forall_mem_cons, List.forall_mem_cons]
    change W k ∣ c+a*b ∧ allDiv k (push a 1 b p) ↔ _
    rw [ih]
    apply and_congr_left
    intro q
    exact shadow (by rw [show c+a*b-c = a*b by omega]; exact Int.dvd_mul_of_dvd_right q.1)

private theorem push_suffix (a c : Int) (p : Poly) (k s : Nat) :
    allDiv k ((push a 1 c p).drop (s+1)) ↔ allDiv k (p.drop s) := by
  induction s generalizing c p with
  | zero =>
    cases p with
    | nil => simp [push,allDiv]
    | cons b p =>
      rw [push,Int.one_mul,List.drop_zero,List.drop_one,List.tail_cons,push_iff]
      exact (List.forall_mem_cons).symm
  | succ s ih =>
    cases p with
    | nil => simp [push,allDiv]
    | cons b p => exact ih _ _

private theorem clear_step (a : Int) (cs : List Int) (i : Nat) :
    (clearFrom i (a::cs)).2 =
    push (-↑i) 1 ((clearFrom i (a::cs)).1 * a) (clearFrom (i+1) cs).2 := by
  cases cs <;> simp [clearFrom, push]
private theorem clear_all (cs : List Int) (i d k : Nat) (len : i+(cs.length-1) = d ∨ cs = []) :
    allDiv k (clearFrom i cs).2 ↔ ∀ j (h : j < cs.length), digit d k (i+j) cs[j] := by
  induction cs generalizing i with
  | nil => simp [clearFrom, allDiv]
  | cons a cs ih =>
    have size := (clear_size i (a::cs)).1
    rw [len.resolve_right (by simp)] at size
    simp only [List.length_cons, Nat.add_sub_cancel, List.cons_ne_nil, or_false] at len
    rw [clear_step, push_iff, ← digit_iff size, ih (i+1) (by cases cs <;> simp_all <;> omega)]
    constructor
    · rintro ⟨ha,hs⟩ j hj
      cases j with
      | zero => exact ha
      | succ j =>
        rw [List.getElem_cons_succ, show i+j.succ = i+1+j by omega]
        exact hs j (by simpa using hj)
    · intro h
      refine ⟨h 0 (by simp), fun j hj => ?_⟩
      rw [show i+1+j = i+j.succ by omega]; exact
        h j.succ (by simpa)

private theorem clear_high (cs : List Int) (i d k s : Nat) (len : i+(cs.length-1) = d ∨ cs = [])
    (hi : ∀ j (h : j < cs.length), s ≤ j → digit d k (i+j) cs[j]) :
    allDiv k ((clearFrom i cs).2.drop s) := by
  induction s generalizing i cs with
  | zero => exact (clear_all cs i d k len).mpr (fun j h => hi j h (Nat.zero_le _))
  | succ s ih =>
    cases cs with
    | nil => simp [clearFrom, allDiv]
    | cons a cs =>
      rw [clear_step]
      apply (push_suffix ..).mpr
      apply ih
      · simp at len
        cases cs <;> simp_all <;> omega
      · intro j hj sj
        rw [show i+1+j = i+j.succ by omega]; exact
          hi j.succ (by simpa) (by omega)

private theorem trim_at (cs : List Int) (i : Nat) (hi : i < (trim cs).length) :
    ∃ h : i < cs.length, (trim cs)[i] = cs[i] := by
  induction cs generalizing i with
  | nil => simp [trim] at hi
  | cons c cs ih =>
    by_cases e : c = 0 ∧ trim cs = []
    · simp [trim,e] at hi
    · simp only [trim, ite_eq_right e] at hi ⊢
      cases i with
      | zero => exact ⟨by simp,rfl⟩
      | succ i =>
        obtain ⟨lt,a⟩ := ih i (by simpa using hi)
        exact ⟨by simpa, a⟩

def DegreeBound (p : Poly) (bound : Nat) : Prop :=
  ∀ k, (∀ a ∈ p, W k ∣ a) → ∀ a ∈ p.drop (bound+1), W (k+1) ∣ a
private theorem clear_suffix {k n : Nat} (le : k ≤ n) (p : Poly) (i s : Nat) :
    allDiv k (((Factor.clear (W n) i p).2).drop s) ↔ allDiv k (((clearFrom i p).2).drop s) := by
  induction p generalizing i s with
  | nil => simp [Factor.clear,clearFrom]
  | cons a p ih =>
    have e : (Factor.clear (W n) i (a::p)).2 =
        ((↑(clearFrom i (a::p)).1 : Int)*a % W n)::(Factor.clear (W n) (i+1) p).2 := by
      rw [← Hensel.mul_mod, ← (Factor.clear_ok (W n) 0 i (a::p)).1]
      cases p <;> simp [Factor.clear,Hensel.mul_mod]
    rw [e,clear_step]
    cases s with
    | zero =>
      rw [List.drop_zero,List.drop_zero,push_iff]
      exact (List.forall_mem_cons).trans (and_congr (mod_preserves le _) (ih (i+1) 0))
    | succ s => rw [push_suffix,List.drop_succ_cons,ih]

private theorem top_le {g : Nat} (p : Poly) (s : Nat) (h : allDiv (g+1) (p.drop s)) :
    topOdd (divide g p) ≤ s := by
  induction p generalizing s with
  | nil => simp [divide,topOdd]
  | cons a p ih =>
    change topOdd (a / W g :: divide g p) ≤ _
    rw [topOdd]
    cases s with
    | succ s =>
      have := ih s h
      dsimp only; split <;> (try split) <;> omega
    | zero =>
      obtain ⟨ha,hp⟩ := List.forall_mem_cons.mp h
      have := ih 0 hp
      have even : (2:Int) ∣ a/W g := by
        obtain ⟨v,hv⟩ := ha
        rw [hv,W,W,Int.pow_succ,Int.mul_assoc,Int.mul_ediv_cancel_left _ (pow_ne _)]
        exact Int.dvd_mul_right _ _
      dsimp only; split <;> (try split) <;> omega

theorem prepared_degree {p : Poly} {b : Nat} (ok : DegreeBound (numerator p) b) (w : Nat)
    (pos : 0 < (Factor.prepare w p).1) :
    let z := Factor.prepare w p
    (Factor.lift z.2 z.1).1.degree ≤ b := by
  let n := loss (p.length-1)+w
  let c := (Factor.clear (W n) 0 p).2
  let g := content n c
  have lt : g+1 ≤ n := by change 0<n-g at pos; omega
  have all := (content_iff n g c).mp (Nat.le_refl _)
  have base := (clear_suffix all.1 p 0 0).mp all.2
  have hi := (clear_suffix lt p 0 (b+1)).mpr (ok g base)
  have bound := top_le c (b+1) hi
  exact Nat.le_trans (Factor.lift_length (divide g c) (n-g)) (by omega)

private theorem bound_of_digits {w bound : Nat} (n : Nat) (f : Nat → Int)
    (high : ∀ i d k, bound < i → (∀ j, j<i → digit d k j (diff j f 0 % W w)) →
        digit d (k+1) i (diff i f 0 % W w)) :
    DegreeBound (numerator (compactCoeffs w n f)) bound := by
  let cs := compactCoeffs w n f
  let c := fun i => diff i f 0 % W w
  have eq (i : Nat) (hi : i < cs.length) : cs[i] = c i := by
    unfold cs at *
    revert hi
    rw [compactCoeffs_eq]
    intro hi
    obtain ⟨lt, h⟩ := trim_at _ _ hi
    rw [h]
    simp only [reduce, List.getElem_map]
    exact congrArg (fun z => z % W w) (coeff_at f n i (by simpa [reduce] using lt))
  let d := cs.length-1
  have len : 0+(cs.length-1) = d ∨ cs = [] := .inl (Nat.zero_add _)
  intro k all
  have low := (clear_all cs 0 d k len).mp all
  apply clear_high cs 0 d _ _ len
  intro i hi ge
  rw [eq _ hi, Nat.zero_add]
  apply high i d k ge
  intro j hj
  have a := low j (by omega)
  rw [eq, Nat.zero_add] at a
  exact a

/-! ## 非倍化位相
巡回加群上で差分 F を 2(aI + N) と書く。生成元で半分を一度選び、
その多項式をすべての状態に作用させる。N の各項は D を含む。
-/
def singleCutoff (m : Nat) := max 1 (m*m.log2) - 1
private theorem swap_power (A B : Linear M) (eq : ∀ x, A (B x) = B (A x))
    (n : Nat) (x : M) : A (power B n x) = power B n (A x) := by
  induction n with
  | zero => rfl
  | succ n ih => exact (eq _).trans (congrArg _ ih)
private def action (D : Linear M) (c : Nat → Int) (m : Nat) : Linear M where
  apply x := sumM (fun i => c i • power D i x) m
  onZero := by
    induction m with
    | zero => rfl
    | succ m ih => rw [sumM,ih,(power D m).onZero,IntModule.zsmul_zero,AddCommMonoid.add_zero]
  onAdd x y := by
    induction m with
    | zero => exact (AddCommMonoid.add_zero _).symm
    | succ m ih =>
      rw [sumM,sumM,sumM,ih,(power D m).onAdd,IntModule.zsmul_add]
      grind
  onScale z x := by
    induction m with
    | zero => exact (IntModule.zsmul_zero z).symm
    | succ m ih =>
      rw [sumM,sumM,ih,(power D m).onScale,IntModule.zsmul_add,← IntModule.mul_zsmul,
        ← IntModule.mul_zsmul,Int.mul_comm (c m)]

private theorem action_comm (D : Linear M) (c : Nat → Int) (m : Nat) (x : M) :
    D (action D c m x) = action D c m (D x) := by
  change D (sumM _ m) = sumM _ m
  rw [power_sum_map]
  apply sumM_congr
  intro i _
  rw [D.onScale,swap_power D D (fun _ => rfl)]

/-- 生成元で一度だけ因子を外す。得られた D の多項式は全状態で同じ式を満たす。 -/
private theorem phase_factor {m : Nat} {D : Linear M} {h : M} (gen : Generated D h m)
    (s : Nat) (t : Int) (fac : Layer t (phaseDiff (advance D) s h)) :
    ∃ c, ∀ x, phaseDiff (advance D) s x = t • action D c m x := by
  let F := phaseDiff (advance D) s
  obtain ⟨y,hy⟩ := fac
  obtain ⟨c,hc⟩ := gen y
  let L := action D c m
  have fD (x : M) : F (D x) = D (F x) := by
    let A := advance D
    have comm (z : M) : D (A z) = A (D z) := D.onAdd _ _
    change power A _ (D x) - D x = D (power A _ x - x)
    rw [show ∀ u v, D (u-v) = D u - D v from fun u v => by
      have e := D.onAdd (u-v) v
      rw [AddCommGroup.sub_add_cancel] at e; grind, swap_power D A comm]
  have base : F h = t • L h := by rw [show F h = _ from hy,hc]; rfl
  refine ⟨c,fun x => ?_⟩
  have cl : Closed (fun z => F z = t • L z) := by
    refine ⟨by rw [F.onZero,L.onZero,IntModule.zsmul_zero],?_,?_⟩
    · intro u v hu hv; rw [F.onAdd,L.onAdd,hu,hv,IntModule.zsmul_add]
    · intro k u hu; rw [F.onScale,L.onScale,hu,← IntModule.mul_zsmul,← IntModule.mul_zsmul,Int.mul_comm]
  apply span_induct cl (v:=fun i => power D i h) _ (gen x)
  intro i _
  rw [swap_power F D fD,base,(power D i).onScale,
    swap_power L D (fun z => (action_comm D c m z).symm)]

private theorem shape {m w : Nat} {D : Linear M} {h : M} (gen : Generated D h m)
    (test : power D (m*w) h = 0) :
    ∃ (a : Int) (N : Linear M), (∀ x, phaseDiff (advance D) (singleStride m) x =
      (2:Int) • (a • x + N x)) ∧ ∀ x, power N (m*w) x = 0 := by
  let F := phaseDiff (advance D) (singleStride m)
  have half := finite_to_internal_halving gen ⟨m*w,test⟩
  obtain ⟨c,all⟩ := phase_factor gen (singleStride m) 2 (dyadic_suffices (dyadic_stride_enough m) half h)
  let L := action D c m
  let a := if m=0 then 0 else c 0
  let N : Linear M := {
    apply := fun x => L x - a • x
    onZero := by rw [L.onZero,IntModule.zsmul_zero,AddCommGroup.sub_self]
    onAdd := by intro x y; rw [L.onAdd,IntModule.zsmul_add]; grind
    onScale := by
      intro z x
      rw [L.onScale,IntModule.zsmul_sub,← IntModule.mul_zsmul,← IntModule.mul_zsmul,Int.mul_comm a] }
  have comm (x : M) : N (D x) = D (N x) := by
    have e := D.onAdd (N x) (a • x)
    change D (L x - a • x + a • x) = D (N x) + D (a • x) at e
    rw [AddCommGroup.sub_add_cancel, D.onScale, action_comm D c m] at e
    change L (D x) - a • D x = _
    grind
  refine ⟨a,N,?_,?_⟩
  · intro x
    change F x = (2:Int) • (a • x + (L x - a • x))
    rw [show a • x + (L x - a • x) = L x by grind]
    exact all x
  · have range (x : M) : ∃ z, N x = D z := by
      have aux (n : Nat) :
          ∃ z, sumM (fun i => c i • power D i x) n = (if n=0 then (0:Int) else c 0) • x + D z := by
        induction n with
        | zero => exact ⟨0,by simp [sumM, IntModule.zero_zsmul,D.onZero,AddCommMonoid.add_zero]⟩
        | succ n ih =>
          cases n with
          | zero =>
            exact ⟨0, by rw [sumM,sumM,D.onZero,AddCommMonoid.zero_add,AddCommMonoid.add_zero]; rfl⟩
          | succ n =>
            obtain ⟨z,hz⟩ := ih
            refine ⟨z + c (n+1) • power D n x,?_⟩
            rw [sumM,hz,D.onAdd,D.onScale,AddCommMonoid.add_assoc]
            rfl
      obtain ⟨z,hz⟩ := aux m
      refine ⟨z,?_⟩
      change L x - a • x = D z
      have : L x = a • x + D z := hz
      grind
    have step (i : Nat) (x : M) : ∃ z, power N i x = power D i z := by
      induction i with
      | zero => exact ⟨x,rfl⟩
      | succ i ih =>
        obtain ⟨z,hz⟩ := ih
        obtain ⟨u,hu⟩ := range z
        refine ⟨u,?_⟩
        change N (power N i x) = _
        rw [hz,swap_power N D comm,hu,power_add D i 1]; rfl
    intro x
    obtain ⟨z,hz⟩ := step (m*w) x
    obtain ⟨b,hb⟩ := gen z
    rw [hz,hb,power_sum_map]
    apply sumM_closed (P := fun x : M => x=0) rfl (by rintro x y rfl rfl; exact AddCommMonoid.add_zero _)
    intro i _
    rw [(power D _).onScale,← power_add,Nat.add_comm,power_add,test,(power D _).onZero,
      IntModule.zsmul_zero]

private theorem gain {w m : Nat} (word : WordTorsion M w) (co : Coordinates M w m)
    (N : Linear M) (x : M) (dead : power N (m*w) x = 0) {f : M → Int} (law : Reads w f)
    {q i l : Nat} (fit : q ≤ w) (size : m*l ≤ i)
    (init : ∀ j, j < m → W (q-l) ∣ f (power N j x)) : W q ∣ f (power N i x) := by
  let U := restrict N x
  let v : Hull N x := ⟨x,.base⟩
  have gen := generate_hull word co N x
  have half := finite_to_internal_halving gen
    ⟨m*w, Subtype.ext ((restrict_power N x _ v).1.trans dead)⟩
  obtain ⟨y,hy⟩ := layered_iterate (power U m) 2 half l (power U (i-m*l) v)
  rw [block_power,← power_add,Nat.add_sub_of_le size] at hy
  have obs : Reads w (fun u : Hull N x => f u.val) := fun a b => law a.val b.val
  have low : W (q-l) ∣ f y.val := by
    apply span_induct (kernel_closed obs (by omega : q-l ≤ w)) (v:=fun j => power U j v)
      (n:=m) _ (gen y)
    intro j hj
    exact (congrArg (fun z => W (q-l) ∣ f z) (restrict_power N x j v).1).mpr (init j hj)
  have eq : power N i x = W l • y.val :=
    (restrict_power N x i v).1.symm.trans (congrArg Subtype.val hy)
  rw [eq,shadow (weaken fit (read_scale law _ _)),factor_shift]
  exact low

/-! ### スカラー部分を取り除く二項変換
sumM で対角より前だけを足し、対角成分 c i を最後に戻す。
-/
private def lower (b : Int) (c : Nat → Int) (i n : Nat) :=
  sumM (fun j => choose i j * b^(i-j) * c j) n
private def binomial (b : Int) (c : Nat → Int) (i : Nat) := lower b c i i + c i
private theorem binomial_step (b : Int) (c : Nat → Int) (i : Nat) :
    binomial b c (i+1) = binomial b (fun j => c (j+1)) i + b * binomial b c i := by
  have aux (n : Nat) (le : n ≤ i) :
      lower b c (i+1) (n+1) = lower b (fun j => c (j+1)) i n + b*lower b c i (n+1) := by
    unfold lower
    induction n with
    | zero => simp only [sumM,choose,Nat.sub_zero,Int.pow_succ]; grind
    | succ n ih =>
      have e : i-n = i-(n+1)+1 := by omega
      rw [sumM,ih (by omega)]
      conv => rhs; lhs; rw [sumM]
      conv => rhs; rhs; rhs; rw [sumM]
      rw [choose, Nat.succ_sub_succ_eq_sub, e, Int.pow_succ]
      grind
  have diag : choose i i = 1 := by
    clear aux
    induction i with
    | zero => rfl
    | succ i ih => rw [choose,ih,choose_above (by omega),Int.add_zero]
  unfold binomial
  rw [aux i (Nat.le_refl _)]
  unfold lower
  conv => lhs; lhs; rhs; rhs; rw [sumM]
  rw [diag,Nat.sub_self,Int.pow_zero]
  grind

private theorem choose_fac (i j : Nat) (le : j ≤ i) :
    choose i j * (fac j : Int) * fac (i-j) = fac i := by
  induction j with
  | zero => simp [choose,fac]
  | succ j ih =>
    have e : (i-j : Int) = ↑(i-(j+1)+1) := by omega
    have a := adjacent i j
    rw [e] at a
    have h := ih (by omega)
    rw [show i-j = i-(j+1)+1 by omega] at h
    conv at h => lhs; rhs; rw [fac, Int.natCast_mul]
    rw [fac,Int.natCast_mul]
    simp only [Int.natCast_add, Int.natCast_one] at *
    grind

private theorem choose_order (i j : Nat) (le : j ≤ i) :
    W (loss i-loss j-loss (i-j)) ∣ choose i j := by
  have remove (n k : Nat) (x : Int) (d : W k ∣ (fac n : Int)*x) : W (k-loss n) ∣ x := by
    obtain ⟨u,hu,e⟩ := factorial_odd_part n
    have t : (fac n : Int)*x = W (loss n) * ((u:Int)*x) := by
      rw [e,Int.natCast_mul,Int.natCast_pow,Int.mul_assoc]; rfl
    rwa [t,factor_shift,odd_cancel (show (u:Int)%2=1 by omega)] at d
  apply remove
  apply remove
  rw [show (fac j : Int) * (↑(fac (i-j)) * choose i j) =
    choose i j * fac j * fac (i-j) by grind,choose_fac i j le]
  obtain ⟨u,_,e⟩ := factorial_odd_part i
  exact ⟨u,by rw [e,Int.natCast_mul,Int.natCast_pow];rfl⟩

private theorem binomial_high {b : Int} (even : (2:Int) ∣ b) (c : Nat → Int)
    {d k i : Nat} (early : ∀ j, j<i → digit d k j (c j)) :
    digit d (k+1) i (binomial b c i - c i) := by
  rw [binomial,Int.add_sub_cancel]
  apply sumM_closed (P := fun z : Int => digit d (k+1) i z)
    (Int.dvd_zero _) (fun ha hb => Int.dvd_add ha hb)
  intro j lt
  have prod {u v : Nat} {x y : Int} (dx : W u ∣ x) (dy : W v ∣ y) : W (u+v) ∣ x*y := by
    rw [W,Int.pow_add]
    exact Int.mul_dvd_mul dx dy
  have bpow : W (i-j) ∣ b^(i-j) := by
    obtain ⟨a,ha⟩ := even
    exact ⟨a^(i-j),by rw [ha,Int.mul_pow]⟩
  have big := prod (prod (choose_order i j (by omega)) bpow) (early j lt)
  have := (bits (i-j)).2 (by omega)
  exact weaken (by omega) big

private theorem binomial_read {w : Nat} {F N : Linear M} {a : Int} {f : M → Int}
    (splitF : ∀ x, F x = (2:Int) • (a • x + N x)) (law : Reads w f)
    (i : Nat) (x : M) (c : Nat → Int) (ok : ∀ j, W w ∣ c j - f (power F j x)) :
    W w ∣ binomial (-(2*a)) c i - W i*f (power N i x) := by
  induction i generalizing x c with
  | zero =>
    simp only [binomial, lower, sumM, Int.zero_add,W,Int.pow_zero,Int.one_mul]
    exact ok 0
  | succ i ih =>
    have step (j : Nat) : W w ∣ c (j+1) - f (power F j (F x)) := by
      have e := ok (j+1)
      rw [power_add F j 1] at e
      exact e
    let y := power N i x
    let u := power N i (F x)
    let v := power N (i+1) x
    have op : u - (2*a) • y = (2:Int) • v := by
      unfold u y v
      rw [splitF,(power N i).onScale,(power N i).onAdd,(power N i).onScale,
        IntModule.zsmul_add,IntModule.mul_zsmul, power_add N i 1]
      rw [AddCommMonoid.add_comm, AddCommGroup.add_sub_cancel]; rfl
    have eq := law u ((2*a) • y)
    rw [op] at eq
    have low := Int.dvd_add (Int.dvd_sub (read_scale law 2 v) eq) (read_scale law (2*a) y)
    obtain ⟨q,hq⟩ := low
    obtain ⟨r,hr⟩ := ih (F x) _ step
    obtain ⟨s,hs⟩ := ih x c ok
    change _ - W i*f u = _ at hr
    change _ - W i*f y = _ at hs
    refine ⟨r - 2*a*s + W i*q,?_⟩
    rw [binomial_step,show W (i+1)=W i*2 from Int.pow_succ ..]
    change _ - _ * f v = _
    grind

/-- 位数から分母による損失を引く。倍化なら (a,b)=(2,0)、
非倍化なら (1,⌊log₂m⌋)。どちらも同じ不等式で 1 ビット増える。 -/
private theorem digit_step {w m i d k : Nat} {c : Nat → Int}
    (canon : ∀ j, c j = c j % W w) (init : ∀ j, j<i → digit d k j (c j))
    (a b : Nat) (z : Nat → Int)
    (space : ∀ j, j<m → j<i ∧ 1+loss i+a*j ≤ loss j+a*i+b)
    (transfer : ∀ j t, j≤i → t≤w → t≤k+1+loss j-loss d → (W t ∣ c j ↔ W (t-a*j) ∣ z j))
    (propagate : ∀ q, q≤w → (∀ j, j<m → W (q-b) ∣ z j) → W q ∣ z i) : digit d (k+1) i (c i) := by
  let t := min w (k+1+loss i-loss d)
  have td : W t ∣ c i := by
    apply (transfer i t (Nat.le_refl _) (Nat.min_le_left ..) (Nat.min_le_right ..)).mpr
    apply propagate _ (by unfold t;omega)
    intro j hj
    obtain ⟨lt,room⟩ := space j hj
    let q := t-a*i-b
    have mono := Nat.mul_le_mul_left a (Nat.le_of_lt lt)
    change W q ∣ _
    by_cases zero : q = 0
    · simp [zero,W]
    have h : q+a*j ≤ k+loss j-loss d := by unfold q t at *; omega
    have e := (transfer j (q+a*j) (by omega) (by unfold q t;omega) (by omega)).mp
      (weaken h (init j lt))
    rwa [Nat.add_sub_cancel] at e
  by_cases fit : k+1+loss i-loss d ≤ w
  · exact weaken (by unfold t;omega) td
  · rw [canon,Int.emod_eq_zero_of_dvd (weaken (by unfold t;omega) td)]; exact Int.dvd_zero _

private theorem single_gap {m i j : Nat} (low : j < m) (high : singleCutoff m < i) :
    j<i ∧ 1+loss i+1*j ≤ loss j+1*i+m.log2 := by
  have l := (Nat.le_log2 (n:=m) (by omega)).mpr (Nat.le_trans (bits j).1 low)
  have hi := (bits i).2 (by omega)
  unfold singleCutoff at high
  by_cases one : m ≤ 1
  · omega
  have sm : 1 ≤ m.log2 := (Nat.le_log2 (by omega)).mpr (by omega)
  have := Nat.le_mul_of_pos_right m sm
  omega

def phaseCap (m : Nat) (twice : Bool) :=
  if twice then cutoff m else singleCutoff m
private theorem degree_gen {w m : Nat} {D : Linear M} {h : M} {read : M → Int}
    (word : WordTorsion M w) (co : Coordinates M w m) (gen : Generated D h m) (law : Reads w read)
    (test : power D (m*w) h = 0) (n r : Nat) (twice : Bool) :
    DegreeBound (numerator (compactCoeffs w n
      (phase (fun j => read (power (advance D) j h)) (phaseStep m twice) r))) (phaseCap m twice) := by
  let A := advance D
  let s := phaseStep m twice
  let x := power A r h
  let F := phaseDiff A s
  let f := phase (fun j => read (power A j h)) s r
  let c := fun i => diff i f 0 % W w
  have ok (i : Nat) : W w ∣ c i - read (power F i x) := by
    have di : W w ∣ diff i f 0 - read (power F i x) := by simpa [f,F,x] using phase_value law A h s r i 0
    have z := Int.emod_add_mul_ediv (diff i f 0) (W w)
    obtain ⟨q,hq⟩ := di
    exact ⟨q - diff i f 0 / W w,by unfold c; rw [Int.mul_sub]; omega⟩
  have canon (i : Nat) : c i = c i % W w := (Int.emod_emod ..).symm
  apply bound_of_digits n f
  intro i d k hi low
  cases twice with
  | false =>
    obtain ⟨a,N,e,dead⟩ := shape gen test
    apply digit_step (m:=m) canon low 1 m.log2 (fun j => read (power N j x))
      (fun _ hj => single_gap hj hi)
    · intro j t le fit room
      have b := binomial_high (b:= -(2*a)) (by omega) c (i:=j) (d:=d) (k:=k)
        (fun u hu => low u (by omega))
      rw [← shadow (weaken room b), shadow (weaken fit (binomial_read e law j x c ok)),
        factor_shift,Nat.one_mul]
    · intro q fit early
      have size : m*m.log2 ≤ i := by change singleCutoff m < i at hi; unfold singleCutoff at hi;omega
      exact gain word co N x (dead x) law fit size early
  | true =>
    have half := finite_to_internal_halving gen ⟨m*w,test⟩
    have even := dyadic_suffices (dyadic_stride_enough m) half
    obtain ⟨v,eq⟩ := phase_factor gen s 4 (doubled_internal_layer A _ even h)
    let L := action D v m
    apply digit_step (m:=m) canon low 2 0 (fun j => read (power L j x))
    · intro j hj
      obtain ⟨lt,room⟩ := gap hj hi
      have := loss_le j
      omega
    · have pow (j : Nat) : power F j x = W (2*j) • power L j x := by
        induction j with
        | zero => rw [Nat.mul_zero,W,Int.pow_zero,IntModule.one_zsmul]; rfl
        | succ j ih =>
          change F (power F j x) = W (2*(j+1)) • L (power L j x)
          rw [ih,F.onScale,eq,← IntModule.mul_zsmul,Nat.mul_succ,W,W,Int.pow_add]
          rfl
      intro j t _ fit _
      rw [shadow (weaken fit (ok j)),pow,shadow (weaken fit (read_scale law _ _)),factor_shift]
    · intro q fit early
      obtain ⟨_,rec⟩ := coordinate_recurrence word co L x
      have cl := kernel_closed law fit
      exact recurrence_closed rec cl.zero cl.add cl.mul early i

private theorem both_degrees {w m : Nat} (word : WordTorsion M w) (co : Coordinates M w m)
    (D : Linear M) (h : M) {read : M → Int} (law : Reads w read)
    (test : power D (m*w) h = 0) (n r : Nat) (twice : Bool) :
    DegreeBound (numerator (compactCoeffs w n
      (phase (fun j => read (power (advance D) j h)) (phaseStep m twice) r))) (phaseCap m twice) := by
  let f := fun x : Hull D h => read x.val
  let a : Hull D h := ⟨h,.base⟩
  have test' : power (restrict D h) (m*w) a = 0 :=
    Subtype.ext ((restrict_power D h _ a).1.trans test)
  have eq (j : Nat) : f (power (advance (restrict D h)) j a) = read (power (advance D) j h) :=
    congrArg read (restrict_power D h j a).2
  let sub : Coordinates (Hull D h) w m :=
    ⟨fun i x => co.read i x.val, fun i hi x y => co.linear i hi x.val y.val,
      fun x ok => Subtype.ext (co.detect x.val ok)⟩
  have q := degree_gen (fun x => Subtype.ext (word x.val)) sub (generate_hull word co D h)
    (read := f) (fun x y => law x.val y.val) test' n r twice
  rw [show (fun j => read (power (advance D) j h)) =
    (fun j => f (power (advance (restrict D h)) j a)) from (funext eq).symm]
  exact q

theorem admitted_degree {w m : Nat} (word : WordTorsion M w) (co : Coordinates M w m)
    (D : Linear M) (h : M) {read : M → Int} (law : Reads w read)
    (test : power D (m*w) h = 0) (n r : Nat) :
    DegreeBound (numerator (compactCoeffs w n
      (phase (fun j => read (power (advance D) j h)) (stride m) r))) (cutoff m) :=
  both_degrees word co D h law test n r true
theorem undoubled_degree {w m : Nat} (word : WordTorsion M w) (co : Coordinates M w m)
    (D : Linear M) (h : M) {read : M → Int} (law : Reads w read)
    (test : power D (m*w) h = 0) (n r : Nat) :
    DegreeBound (numerator (compactCoeffs w n
      (phase (fun j => read (power (advance D) j h)) (singleStride m) r))) (singleCutoff m) :=
  both_degrees word co D h law test n r false

/-! ### 観測されない成分を除いても次数上限は同じ
有限性を使うのは証明の中だけ。判定器は周期も部分加群の基底も列挙しない。
-/
private theorem repetition {w r : Nat} (co : Coordinates M w r) (v : Nat → M) :
    ∃ i j : Nat, i < j ∧ v i = v j := by
  let row := fun (x : M) i => (co.read i x % W w).toNat
  let key := fun n (x : M) => (List.range n).map (row x)
  have finite (n : Nat) : ∃ xs : List (List Nat), ∀ x, key n x ∈ xs := by
    induction n with
    | zero => exact ⟨[[]],by simp [key]⟩
    | succ n ih =>
      obtain ⟨xs,h⟩ := ih
      refine ⟨xs.flatMap (fun l => (List.range (W w).toNat).map (fun z => l++[z])),fun x => ?_⟩
      have pos : 0 < W w := Int.pow_pos (by decide)
      have := Int.emod_lt_of_pos (co.read n x) pos
      exact List.mem_flatMap.mpr ⟨_,h x,List.mem_map.mpr
        ⟨row x n,List.mem_range.mpr (by unfold row;omega),by simp [key,List.range_succ]⟩⟩
  obtain ⟨xs,h⟩ := finite r
  apply Classical.byContradiction; intro no
  have inj (i j : Nat) (ne : i ≠ j) : key r (v i) ≠ key r (v j) := by
    intro eq
    suffices v i = v j by
      rcases Nat.lt_or_gt_of_ne ne with lt | lt
      · exact no ⟨_,_,lt,this⟩
      · exact no ⟨_,_,lt,this.symm⟩
    suffices v i - v j = 0 by grind
    apply co.detect
    intro a ha
    have z := List.map_inj_left.mp eq a (List.mem_range.mpr ha)
    unfold row at z
    apply (shadow (co.linear a ha _ _)).mpr
    rw [Int.dvd_iff_emod_eq_zero,← Int.emod_eq_emod_iff_emod_sub_eq_zero]
    have := Int.emod_nonneg (co.read a (v i)) (pow_ne w)
    have := Int.emod_nonneg (co.read a (v j)) (pow_ne w)
    omega
  have nd : ((List.range (xs.length+1)).map (fun j => key r (v j))).Nodup :=
    List.pairwise_map.mpr (List.Pairwise.imp (fun {i j} => inj i j) List.nodup_range)
  have le := nd.length_le_of_subset (l₂:=xs) (by
    intro a ha; obtain ⟨j,_,rfl⟩ := List.mem_map.mp ha; exact h _)
  simp at le; omega

private theorem dyadic_dead {w r : Nat} (word : WordTorsion M w) {D : Linear M} {h : M}
    (gen : Generated D h r) (e k : Nat) (dead : power (phaseDiff (advance D) (2^e)) k h = 0) :
    power D (r*w) h = 0 := by
  let F := phaseDiff (advance D) (2^e)
  have eq (j : Nat) : ∃ z : M, power F j h = power D (2^e*j) h + (2:Int) • z := by
    induction j with
    | zero => exact ⟨0,by simp [power,IntModule.zsmul_zero,AddCommMonoid.add_zero]⟩
    | succ j ih =>
      obtain ⟨a,ha⟩ := ih
      let x := power D (2^e*j) h
      obtain ⟨b,hb⟩ := dyadic_approx D e x
      have g : F x = power D (2^e) x + (2:Int) • b := by
        change power (advance D) (2^e) x - x = _; rw [hb];grind
      refine ⟨b+F a,?_⟩
      change F (power F j h) = _
      rw [ha,F.onAdd,F.onScale,Nat.mul_succ,Nat.add_comm,power_add,IntModule.zsmul_add]
      change F x+_ = _; rw [g,AddCommMonoid.add_assoc]
  obtain ⟨z,hz⟩ := eq k
  have even (x : M) : Layer 2 (power D (2^e*k) x) := by
    obtain ⟨c,hc⟩ := gen x
    rw [hc,power_sum_map]
    apply sumM_closed (layer_zero 2) layer_add
    intro i _
    rw [(power D _).onScale,← power_add,Nat.add_comm,power_add]
    apply layer_scale
    have hz' : power D (2^e*k) h = (2:Int) • (0-z) := by
      rw [IntModule.zsmul_sub,IntModule.zsmul_zero]
      change power F k h = 0 at dead
      grind
    rw [hz',(power D i).onScale]; exact ⟨_,rfl⟩
  exact (membership_test word gen).mp ⟨_,internal_halving_to_test word even⟩

private theorem onSub (A : Linear M) (x y : M) : A (x-y) = A x-A y := by
  have h := A.onAdd (x-y) y; rw [AddCommGroup.sub_add_cancel] at h; grind
theorem observed_degree {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (A : Linear M) (h : M) {read : M → Int} (law : Reads w read) (n a : Nat) (twice : Bool)
    (pass : testPhase A (power (phaseDiff A (phaseStep r twice)) n) h read r w) :
    DegreeBound (numerator (compactCoeffs w n
      (phase (fun j => read (power A j h)) (phaseStep r twice) a))) (phaseCap r twice) := by
  let D := difference A
  have back : advance D = A := by
    apply lin_ext; intro x; change x+(A x-x)=A x; grind
  let s := phaseStep r twice
  let F := phaseDiff A s
  obtain ⟨i,j,lt,eq⟩ := repetition co (fun k => power F ((n+1)*k) h)
  let b := (n+1)*(j-i)
  let c := (n+1)*i
  let y := h - power F b h
  have dead : power F c y = 0 := by
    rw [show y=h-power F b h from rfl,onSub,←power_add,
      show c+b=(n+1)*j by unfold c b;rw [← Nat.mul_add,Nat.add_sub_of_le (by omega)]]
    change power F c h = power F ((n+1)*j) h at eq; rw [eq,AddCommGroup.sub_self]
  let u : Hull D y := ⟨y,.base⟩
  let R := restrict D y
  have test : power D (r*w) y = 0 := by
    obtain ⟨e,he⟩ : ∃ e, s=2^e := by
      cases twice
      · exact ⟨strideExponent r,rfl⟩
      · exact ⟨strideExponent r+1,(Nat.two_pow_succ _).symm⟩
    have kill : power (phaseDiff (advance R) (2^e)) c u = 0 := by
      rw [← he]; apply Subtype.ext
      suffices ∀ k, (power (phaseDiff (advance R) s) k u).val = power F k y from (this c).trans dead
      intro k
      induction k with
      | zero => rfl
      | succ k ih =>
        let z := power (phaseDiff (advance R) s) k u
        change (power (advance R) s z).val - z.val = power A s (power F k y) - power F k y
        rw [(restrict_power D y s z).2,back,show z.val = _ from ih]
    have e' := dyadic_dead (fun x => Subtype.ext (word x.val)) (generate_hull word co D y) e c kill
    exact (restrict_power D y (r*w) u).1.symm.trans (congrArg Subtype.val e')
  have quiet (k : Nat) (le : n ≤ k) (t : Nat) : W w ∣ read (power F k (power A t h)) := by
    obtain ⟨k,rfl⟩ := Nat.le.dest le
    clear le
    induction k generalizing t with
    | zero =>
      have z := (shadow (phase_value law A h s t n 0)).mp
        (accepted (preserves_of_coord word co A h) law s n pass t 0)
      simpa [F] using z
    | succ k ih =>
      rw [← Nat.add_assoc,power_add F (n+k) 1]
      change W w ∣ read (power F (n+k) (power A s (power A t h)-power A t h))
      rw [onSub,←power_add]
      exact (kernel_closed law (Nat.le_refl _)).sub (ih _) (ih _)
  have agree (t : Nat) : read (power A t y)%W w = read (power A t h)%W w := by
    have comm (x : M) : power A t (F x) = F (power A t x) := by
      change power A t (power A s x-x) = power A s (power A t x)-power A t x
      rw [onSub,←power_add,←power_add,Nat.add_comm]
    rw [show y=h-power F b h from rfl,onSub,swap_power _ _ comm,
      Int.emod_eq_emod_iff_emod_sub_eq_zero,← Int.dvd_iff_emod_eq_zero]
    have q := quiet b (by have := Nat.le_mul_of_pos_right (n+1) (show 0<j-i by omega);omega) t
    obtain ⟨z,hz⟩ := Int.dvd_sub (law (power A t h) (power F b (power A t h))) q
    exact ⟨z,by omega⟩
  have d := both_degrees word co D y law test n a twice
  rw [back] at d
  simpa only [compactCoeffs,phase,agree] using d

/-- 判定を通った位相で、実際に生成する係数から持ち上げる因子の次数上限。 -/
theorem lift_degree_cap {w r : Nat} (word : WordTorsion M w) (co : Coordinates M w r)
    (A : Linear M) (h : M) {read : M → Int} (law : Reads w read) (n a : Nat) (twice : Bool)
    (pass : testPhase A (power (phaseDiff A (phaseStep r twice)) n) h read r w) :
    let F := phaseDiff A (phaseStep r twice)
    let cs := (collect F read n (power A a h) #[]).toList
    let z := Factor.prepare w (compact w cs)
    0 < z.1 → (Factor.lift z.2 z.1).1.degree ≤ phaseCap r twice := by
  dsimp only
  rw [collected law]
  exact prepared_degree (observed_degree word co A h law n a twice pass) w
end Dyadic.Orbit

-- Rows
namespace Dyadic.Orbit
open Lean.Grind
variable {M : Type u} [IntModule M]
/-! ## 非零観測の行を順に圧縮する
各座標に高々 1 行を置き、その位置で最小の位数を持つ行を残す。
奇数倍なら観測の零判定を保てるので、逆元や体上の除算は使わない。
-/
namespace Rows
variable {w r : Nat}
abbrev Table (M : Type u) := List (Option M)
def rows (t : Table M) : List M := t.filterMap id
def Quiet (w : Nat) (f : M → Int) (xs : List M) := ∀ x ∈ xs, W w ∣ f x
private def vanishes (co : Coordinates M w r) (i : Nat) (x : M) := ∀ j, j<i → W w ∣ co.read j x
private def valid (co : Coordinates M w r) : Nat → Table M → Prop
  | i, [] => i=r
  | i, o::t => i<r ∧ (∀ x ∈ o, vanishes co i x) ∧ valid co (i+1) t
def score (co : Coordinates M w r) : Nat → Table M → Nat
  | _, [] => 0
  | i, o::t =>
    (match o with | none => 0 | some x => w - valuation w (co.read i x)) + score co (i+1) t
private def cancel (w : Nat) (f : M → Int) (p x : M) :=
  let d := W (valuation w (f p))
  (f p / d) • x - (f x / d) • p
def insert (co : Coordinates M w r) : Nat → Table M → M → Table M
  | _, [], _ => []
  | i, o::t, x =>
    let f := co.read i
    if W w ∣ f x then o :: insert co (i+1) t x else
    match o with
    | none => some x :: t
    | some y =>
      if valuation w (f y) ≤ valuation w (f x) then
        some y :: insert co (i+1) t (cancel w f y x)
      else some x :: insert co (i+1) t (cancel w f x y)
private theorem cancel_spec (co : Coordinates M w r) {i : Nat} (lt : i<r)
    {p x : M} (hp : vanishes co i p) (hx : vanishes co i x)
    (le : valuation w (co.read i p) ≤ valuation w (co.read i x))
    (small : valuation w (co.read i p) < w) {g : M → Int} (law : Reads w g) :
    vanishes co (i+1) (cancel w (co.read i) p x) ∧
    (W w ∣ g p → (W w ∣ g (cancel w (co.read i) p x) ↔ W w ∣ g x)) := by
  let f := co.read i
  let k := valuation w (f p)
  let a := f p / W k
  let b := f x / W k
  have da : W k * a = f p := Int.mul_ediv_cancel' ((valuation_iff w k (f p)).mp (Nat.le_refl _)).2
  have db : W k * b = f x := Int.mul_ediv_cancel' ((valuation_iff w k (f x)).mp le).2
  have odd : a%2=1 := by
    by_cases ev : (2:Int) ∣ a
    · have h : W (k+1) ∣ f p := by
        rw [← da,W,Int.pow_succ]
        exact Int.mul_dvd_mul (Int.dvd_refl _) ev
      have bad := (valuation_iff w (k+1) (f p)).mpr ⟨Nat.succ_le_of_lt small,h⟩
      exact False.elim (Nat.not_succ_le_self _ bad)
    · omega
  constructor
  · intro j hj
    change W w ∣ co.read j (a • x - b • p)
    apply read_combine (co.linear j (by omega))
    by_cases e : j=i
    · subst j
      change W w ∣ a*f x - b*f p
      rw [← db,← da,show a*(W k*b)-b*(W k*a)=0 by grind]
      exact Int.dvd_zero _
    · exact Int.dvd_sub (Int.dvd_mul_of_dvd_right (hx _ (by omega)))
        (Int.dvd_mul_of_dvd_right (hp _ (by omega)))
  · intro dp
    let Z := kernel_closed law (Nat.le_refl _)
    change W w ∣ g (a • x - b • p) ↔ _
    constructor
    · intro h
      have e : W w ∣ g (a • x) := by
        have m := Z.add h (Z.mul b dp)
        rwa [AddCommGroup.sub_add_cancel] at m
      rwa [shadow (read_scale law a x),odd_cancel odd] at e
    · exact fun h => Z.sub (Z.mul _ h) (Z.mul _ dp)

private theorem insert_spec (co : Coordinates M w r) {g : M → Int} (law : Reads w g)
    (i : Nat) (t : Table M) (x : M) (ok : valid co i t) (hx : vanishes co i x) :
    let u := insert co i t x
    valid co i u ∧ (u = t ∨ score co i t < score co i u) ∧
      (Quiet w g (rows u) ↔ W w ∣ g x ∧ Quiet w g (rows t)) := by
  induction t generalizing i x with
  | nil =>
    have e : x=0 := co.detect x (by intro j hj; exact hx j (by rwa [show i=r from ok]))
    have z : W w ∣ g x := by rw [e]; exact (kernel_closed law (Nat.le_refl _)).zero
    exact ⟨ok,Or.inl rfl,(and_iff_right z).symm⟩
  | cons o t ih =>
    obtain ⟨lt,ho,ht⟩ := ok
    simp only [insert]
    split
    · next h =>
      have more : vanishes co (i+1) x := by
        intro j hj
        by_cases e : j=i
        · rwa [e]
        · exact hx _ (by omega)
      obtain ⟨v,rise,iff⟩ := ih _ _ ht more
      refine ⟨⟨lt,ho,v⟩,?_,?_⟩
      · rcases rise with same|up
        · rw [same]; exact Or.inl rfl
        · exact Or.inr (by simp only [score]; omega)
      · cases o <;> simp [Quiet,rows] at iff ⊢ <;> grind
    · next nz =>
      have small : valuation w (co.read i x) < w :=
        Nat.lt_of_not_ge fun h => nz ((valuation_iff ..).mp h).2
      cases o with
      | none =>
        refine ⟨⟨lt,by simpa using hx,ht⟩, Or.inr ?_,?_⟩
        · simp only [score]; omega
        · simp [Quiet,rows]
      | some y =>
        have hy := ho y (by simp)
        simp only
        split
        · next le =>
          obtain ⟨z,h⟩ := cancel_spec co lt hy hx le (by omega) law
          obtain ⟨v,rise,iff⟩ := ih _ _ ht z
          refine ⟨⟨lt,ho,v⟩,?_,?_⟩
          · rcases rise with same|up
            · rw [same]; exact Or.inl rfl
            · exact Or.inr (by simp only [score]; omega)
          · simp [Quiet,rows] at iff ⊢
            grind
        · next gt =>
          obtain ⟨z,h⟩ := cancel_spec co lt hx hy (by omega) small law
          obtain ⟨v,rise,iff⟩ := ih _ _ ht z
          refine ⟨⟨lt,by simpa using hx,v⟩,Or.inr ?_,?_⟩
          · simp only [score]
            rcases rise with same|up
            · rw [same]; omega
            · omega
          · simp [Quiet,rows] at iff ⊢
            grind

abbrev Event (M : Type u) := Nat × M
def start (r : Nat) : Table M := List.replicate r none
private theorem start_ok (co : Coordinates M w r) :
    valid co 0 (start r) ∧ rows (start (M:=M) r) = [] := by
  have aux (n i : Nat) (h : i+n=r) :
      valid co i (start n) ∧ rows (start (M:=M) n) = [] := by
    induction n generalizing i with
    | zero => exact ⟨by simpa [start,valid] using h, rfl⟩
    | succ n ih =>
      obtain ⟨v,z⟩ := ih (i+1) (by omega)
      rw [show start (M:=M) (n+1) = none::start n from List.replicate_succ]
      exact ⟨⟨by omega,by simp,v⟩,z⟩
  exact aux _ _ (Nat.zero_add _)

private theorem limits (co : Coordinates M w r) (t : Table M) (i : Nat) (v : valid co i t) :
    (rows t).length+i ≤ r ∧ score co i t ≤ w*(r-i) := by
  induction t generalizing i with
  | nil => exact ⟨by simp [rows]; exact Nat.le_of_eq v,Nat.zero_le _⟩
  | cons o t ih =>
    obtain ⟨lt,_,h⟩ := v
    obtain ⟨a,b⟩ := ih (i+1) h
    rw [show r-i=r-(i+1)+1 by omega,Nat.mul_succ]
    cases o <;> simp [score,rows] at * <;> omega

def basis (co : Coordinates M w r) (es : List (Event M)) : List M :=
  rows (es.foldl (fun t e => insert co 0 t e.2) (start r))
theorem basis_ok (co : Coordinates M w r) {g : M → Int} (law : Reads w g)
    (es : List (Event M)) :
    (basis co es).length ≤ r ∧ (Quiet w g (basis co es) ↔ Quiet w g (es.map Prod.snd)) := by
  have aux (t : Table M) (ok : valid co 0 t) :
      let u := es.foldl (fun a e => insert co 0 a e.2) t
      valid co 0 u ∧ (Quiet w g (rows u) ↔ Quiet w g (rows t) ∧ Quiet w g (es.map Prod.snd)) := by
    induction es generalizing t with
    | nil => exact ⟨ok,by simp [Quiet]⟩
    | cons e es ih =>
      obtain ⟨v,_,eq⟩ := insert_spec co law 0 t e.2 ok (by intro j hj; omega)
      obtain ⟨a,b⟩ := ih _ v
      refine ⟨a,?_⟩
      rw [List.foldl_cons,b,eq]
      simp only [Quiet,List.map_cons,List.forall_mem_cons]
      grind
  obtain ⟨v,z⟩ := start_ok co
  obtain ⟨a,b⟩ := aux _ v
  rw [z,and_iff_right (show Quiet w g [] by simp [Quiet])] at b
  exact ⟨(limits co _ _ a).1,b⟩

/-- イベントの順序を保ち、初めて情報を増やす行だけを残す。 -/
private def thin (co : Coordinates M w r) (t : Table M) : List (Event M) → List (Event M)
  | [] => []
  | e::es =>
    let u := insert co 0 t e.2
    let rest := thin co u es
    if score co 0 t < score co 0 u then e::rest else rest
def ladder (co : Coordinates M w r) := thin co (start r)
def firstHit (w : Nat) (g : M → Int) : List (Event M) → Option Nat
  | [] => none
  | e::es => if W w ∣ g e.2 then firstHit w g es else some e.1
theorem ladder_ok (co : Coordinates M w r) {g : M → Int} (law : Reads w g)
    (es : List (Event M)) :
    (ladder co es).Sublist es ∧ (ladder co es).length ≤ w*r ∧
      firstHit w g (ladder co es) = firstHit w g es := by
  have aux (t : Table M) (ok : valid co 0 t) :
      (thin co t es).Sublist es ∧ (thin co t es).length + score co 0 t ≤ w*r ∧
        (Quiet w g (rows t) → firstHit w g (thin co t es) = firstHit w g es) := by
    induction es generalizing t with
    | nil => exact ⟨.slnil,by simpa [thin] using (limits co t 0 ok).2,fun _ => rfl⟩
    | cons e es ih =>
      obtain ⟨v,rise,eq⟩ := insert_spec co law 0 t e.2 ok (by intro j hj; omega)
      obtain ⟨sub,len,correct⟩ := ih _ v
      rw [thin]
      dsimp only
      split
      · next up =>
        refine ⟨sub.cons_cons e, by rw [List.length_cons]; omega,?_⟩
        intro q
        rw [firstHit,firstHit]
        split
        · next h => exact correct (eq.mpr ⟨h,q⟩)
        · rfl
      · next stop =>
        have same := rise.resolve_right stop
        refine ⟨sub.cons e,by rw [same] at len ⊢;exact len,?_⟩
        intro q
        have h : Quiet w g (rows (insert co 0 t e.2)) := by rwa [same]
        rw [firstHit,ite_eq_left (eq.mp h).1]
        exact correct h
  obtain ⟨v,z⟩ := start_ok co
  obtain ⟨sub,len,hit⟩ := aux _ v
  exact ⟨sub,Nat.le_trans (Nat.le_add_right ..) len,hit (by rw [z];simp [Quiet])⟩

/-! ### 左部分木の要約を使う検索
葉の走査と要約の検査は同じ関数を使い、実際に評価した行数を数える。
-/

inductive Block (M : Type u) where
  | leaf (events : List (Event M))
  | fork (summary : List M) (l r : Block M)
def stored : Block M → Nat
  | .leaf _ => 0
  | .fork s l u => s.length + stored l + stored u
private def scanRows (w : Nat) (g : M → Int) (row : α → M) (key : α → Nat) :
    List α → Option Nat × Nat
  | [] => (none,0)
  | e::es =>
    if W w ∣ g (row e) then
      let v := scanRows w g row key es
      (v.1,v.2+1)
    else (some (key e),1)

def query (w : Nat) (g : M → Int) : Block M → Option Nat × Nat
  | .leaf es => scanRows w g Prod.snd Prod.fst es
  | .fork s l u =>
    let a := scanRows w g id (fun _ => 0) s
    let b := if a.1.isNone then query w g u else query w g l
    (b.1,a.2+b.2)
private def buildAt (co : Coordinates M w r) : Nat → List (Event M) → Block M
  | 0, es => .leaf es
  | h+1, es =>
    let n := r*2^h
    if es.length ≤ n then buildAt co h es else
    let l := es.take n
    .fork (basis co l) (buildAt co h l) (buildAt co h (es.drop n))
def height (r k : Nat) :=
  let n := (k-1)/r
  if n = 0 then 0 else n.log2+1
def build (co : Coordinates M w r) (es : List (Event M)) :=
  if r=0 then Block.leaf [] else buildAt co (height r es.length) es

omit [IntModule M] in
private theorem scan_test (w : Nat) (g : M → Int) (row : α → M) (key : α → Nat)
    (es : List α) :
    (scanRows w g row key es).2 ≤ es.length ∧
      ((scanRows w g row key es).1 = none ↔ Quiet w g (es.map row)) := by
  induction es with
  | nil => exact ⟨Nat.le_refl _,by simp [scanRows,Quiet]⟩
  | cons e es ih =>
    rw [scanRows,List.length_cons]
    split
    · next h =>
      exact ⟨Nat.succ_le_succ ih.1,by simpa [Quiet,h] using ih.2⟩
    · next h => simp [Quiet,h]

omit [IntModule M] in
private theorem leaf_hit (w : Nat) (g : M → Int) (es : List (Event M)) :
    (scanRows w g Prod.snd Prod.fst es).1 = firstHit w g es := by
  induction es with
  | nil => rfl
  | cons e es ih =>
    rw [scanRows,firstHit]
    split
    · exact ih
    · rfl

omit [IntModule M] in
private theorem append_hit (w : Nat) (g : M → Int) (l u : List (Event M)) :
    firstHit w g (l++u) =
      if (firstHit w g l).isNone then firstHit w g u else firstHit w g l := by
  induction l with
  | nil => rfl
  | cons e l ih =>
    simp only [List.cons_append,firstHit]
    split
    · exact ih
    · rfl
private theorem block_ok (co : Coordinates M w r) {g : M → Int} (law : Reads w g)
    (h : Nat) (es : List (Event M)) (fits : es.length ≤ r*2^h) :
    let t := buildAt co h es
    (query w g t).1 = firstHit w g es ∧ (query w g t).2 ≤ r*(h+1) ∧
      stored t ≤ es.length ∧ stored t+r ≤ r*2^h := by
  induction h generalizing es with
  | zero =>
    refine ⟨leaf_hit .., ?_, Nat.zero_le _, by simp [buildAt,stored]⟩
    simpa [query,buildAt] using Nat.le_trans (scan_test w g Prod.snd Prod.fst es).1 fits
  | succ h ih =>
    let n := r*2^h
    have cap : es.length ≤ n+n := by rw [Nat.pow_succ,← Nat.mul_assoc,Nat.mul_two] at fits; exact fits
    have size : r*2^(h+1) = n+n := by rw [Nat.pow_succ,← Nat.mul_assoc,Nat.mul_two]
    rw [buildAt]
    dsimp only
    rw [size,Nat.mul_succ r (h+1)]
    split
    · next small =>
      obtain ⟨a,b,c,d⟩ := ih es small
      exact ⟨a, Nat.le_trans b (Nat.le_add_right ..), c, Nat.le_trans d (Nat.le_add_right ..)⟩
    · next big =>
      let l := es.take n
      let u := es.drop n
      let s := basis co l
      have le : l.length = n := by simp [l,n,Nat.le_of_not_ge big]
      have ue : u.length = es.length-n := List.length_drop
      obtain ⟨a,b,c,d⟩ := ih l (Nat.le_of_eq le)
      obtain ⟨e,f,hg,j⟩ := ih u (by change u.length ≤ n; omega)
      obtain ⟨count,quiet⟩ := basis_ok co law l
      obtain ⟨probes,iff⟩ := scan_test w g id (fun _ => 0) s
      rw [List.map_id,quiet,← (scan_test w g Prod.snd Prod.fst l).2,leaf_hit] at iff
      have route : (scanRows w g id (fun _ => 0) s).1.isNone = (firstHit w g l).isNone := by
        rw [Bool.eq_iff_iff,Option.isNone_iff_eq_none,Option.isNone_iff_eq_none,iff]
      have merge := append_hit w g l u
      rw [show l++u=es from List.take_append_drop ..] at merge
      let t := Block.fork s (buildAt co h l) (buildAt co h u)
      change (query w g t).1 = firstHit w g es ∧ (query w g t).2 ≤ r*(h+1)+r ∧
        stored t ≤ es.length ∧ stored t+r ≤ n+n
      unfold t
      simp only [query,stored,route]
      change s.length ≤ r at count
      change stored (buildAt co h l)+r ≤ n at d
      change stored (buildAt co h u)+r ≤ n at j
      split
      · next z => rw [merge,ite_eq_left z]; exact ⟨e,by omega,by omega,by omega⟩
      · next z => rw [merge,ite_eq_right z]; exact ⟨a,by omega,by omega,by omega⟩

theorem query_ok (co : Coordinates M w r) {g : M → Int} (law : Reads w g)
    (es : List (Event M)) :
    let t := build co es
    (query w g t).1 = firstHit w g es ∧
    (query w g t).2 ≤ r*(height r es.length+1) ∧ stored t ≤ es.length := by
  unfold build
  split
  · next zero =>
    have no : firstHit w g es = none := by
      rw [← leaf_hit, (scan_test w g Prod.snd Prod.fst es).2]
      intro x _
      rw [co.detect x (by intro i hi; omega)]
      exact (kernel_closed law (Nat.le_refl _)).zero
    exact ⟨no.symm,Nat.zero_le _,Nat.zero_le _⟩
  · next pos =>
    have bound : (es.length-1)/r < 2^(height r es.length) := by
      unfold height
      dsimp only
      split
      · next e => rw [e];exact Nat.two_pow_pos _
      · exact Nat.lt_log2_self
    rw [Nat.div_lt_iff_lt_mul (by omega),Nat.mul_comm] at bound
    obtain ⟨a,b,c,_⟩ := block_ok co law _ es (by omega : es.length ≤ r*2^height r es.length)
    exact ⟨a,b,c⟩
end Rows

namespace Words
variable {w r : Nat}

/-- 行と現在値の内積。各座標は法 2^w の代表を使う。 -/
def dot (x y : Words w r) : Int := sumM (fun i => get i x * get i y) r
theorem dot_linear (x : Words w r) : Reads w (dot x) := by
  intro y z
  suffices ∀ n, n ≤ r → W w ∣ sumM (fun i => get i x * get i (y-z)) n -
      (sumM (fun i => get i x * get i y) n - sumM (fun i => get i x * get i z) n) from
    this r (Nat.le_refl _)
  intro n
  induction n with
  | zero => exact fun _ => by simp [sumM]
  | succ n ih =>
    intro le
    have e : W w ∣ get n (y-z) - (get n y - get n z) := coordinates.linear n le y z
    obtain ⟨u,hu⟩ := e
    obtain ⟨v,hv⟩ := ih (by omega)
    refine ⟨v+get n x*u,?_⟩
    rw [sumM,sumM,sumM]
    grind

def prepare (es : List (Rows.Event (Words w r))) :=
  Rows.build coordinates (Rows.ladder coordinates es)
def firstRow (t : Rows.Block (Words w r)) (x : Words w r) (B : Nat) :=
  clip B (Rows.query w (dot x) t).1
end Words

/-- 非零の候補に同順位の優先権を与え、先に到達できる零だけを調べる。 -/
def zeroBudget (B pos : Nat) (nonzero : Option (Nat × Nat)) :=
  match nonzero with
  | none => B
  | some (lap,j) => min B (lap + if pos < j then 1 else 0)
theorem zeroBudget_ok (B pos i : Nat) (a : Option (Nat × Nat)) :
    i < zeroBudget B pos a ↔ i<B ∧ ∀ p ∈ a, i<p.1 ∨ (i=p.1 ∧ pos<p.2) := by
  cases a with
  | none => simp [zeroBudget]
  | some p => simp [zeroBudget]; split <;> omega

namespace Words
variable {w r : Nat}

/-- 順序が未確定の入力は、位置で一度だけ並べ替えてから索引にする。 -/
def compileRows (es : List (Rows.Event (Words w r))) :=
  prepare (es.mergeSort (fun a b => decide (a.1 ≤ b.1)))
private theorem earliest (x : Words w r) (es : List (Rows.Event (Words w r)))
    (sorted : es.Pairwise (fun a b => a.1 ≤ b.1)) :
    First (fun i => ∃ y, (i,y) ∈ es ∧ ¬W w ∣ dot x y) (Rows.firstHit w (dot x) es) := by
  induction es with
  | nil => constructor <;> simp [Rows.firstHit]
  | cons e es ih =>
    obtain ⟨before,tail⟩ := List.pairwise_cons.mp sorted
    rw [Rows.firstHit]
    split
    · next zero =>
      apply (ih tail).congr
      intro i
      simp only [List.mem_cons]
      grind
    · next hit =>
      constructor
      · intro i h
        cases h
        exact ⟨e.2,by simp,hit⟩
      · rintro i ⟨y,mem,_⟩
        refine ⟨e.1,rfl,?_⟩
        rcases List.mem_cons.mp mem with eq|h
        · exact Nat.le_of_eq (congrArg Prod.fst eq.symm)
        · exact before _ h

theorem firstRow_min (es : List (Rows.Event (Words w r))) (x : Words w r) (B : Nat) :
    First (fun i => i < B ∧ ∃ y, (i,y) ∈ es ∧ ¬W w ∣ dot x y)
      (firstRow (compileRows es) x B) := by
  have h := List.pairwise_mergeSort
    (le:=fun a b : Rows.Event (Words w r) => decide (a.1 ≤ b.1))
    (by simp;intros;omega) (by simp;intros;omega) es
  simp only [decide_eq_true_eq] at h
  rw [firstRow,compileRows,prepare,(Rows.query_ok coordinates (dot_linear x) _).1,
    (Rows.ladder_ok coordinates (dot_linear x) _).2.2]
  apply ((earliest x _ h).bounded B).congr
  intro i
  simp

theorem prepare_budget (es : List (Rows.Event (Words w r))) (x : Words w r) :
    let k := (Rows.ladder coordinates es).length
    k ≤ min es.length (w*r) ∧ Rows.stored (prepare es) ≤ k ∧
      (Rows.query w (dot x) (prepare es)).2 ≤ r*(Rows.height r k+1) := by
  obtain ⟨sub,len,_⟩ := Rows.ladder_ok coordinates (dot_linear x) es
  obtain ⟨_,tests,store⟩ := Rows.query_ok coordinates (dot_linear x) (Rows.ladder coordinates es)
  exact ⟨Nat.le_min.mpr ⟨sub.length_le,len⟩,store,tests⟩
end Words
end Dyadic.Orbit

-- PairRows
namespace Dyadic.Orbit.PairRows
/-! ## 2 座標専用の定数回検索
p,q の 2 式から y を消すと (p.b * q.a − q.b * p.a)x だけが残る。
b が法の倍数なら、同値な代表 2^w に置き換えてから消去する。
両立の境界と必要な精度の記録を、同じ「新しい部分だけ追加」で作る。
-/
structure Row where
  key : Nat
  a : Int
  b : Int
  deriving Repr
private def s (w : Nat) (p : Row) := valuation w p.b
private def b (w : Nat) (p : Row) := if W w ∣ p.b then W w else p.b
private def val (w : Nat) (p : Row) (x y : Int) := p.a*x+b w p*y
def direct (w : Nat) (x y : Int) : List Row → Option Nat
  | [] => none
  | p::ps => if W w ∣ p.a*x+p.b*y then direct w x y ps else some p.key
private theorem mul_iff (w : Nat) (p : Row) (t : Nat) (x : Int) :
    W t ∣ b w p*x ↔ t ≤ s w p + valuation t x := by
  have a : ∃ u : Int, u%2=1 ∧ b w p = W (s w p)*u := by
    unfold b
    split
    · next h =>
      have le : w ≤ s w p := (valuation_iff ..).mpr ⟨Nat.le_refl _,h⟩
      have eq := Nat.le_antisymm ((valuation_iff w _ p.b).mp (Nat.le_refl _)).1 le
      exact ⟨1,by decide,by rw [s,eq,Int.mul_one]⟩
    · next h =>
      have nz : p.b≠0 := fun z => h (by rw [z];simp)
      have small : p.b.trailingZeros < w := Nat.lt_of_not_ge fun ge => h ((tz_iff nz _).mp ge)
      refine ⟨p.b/W p.b.trailingZeros,?_,?_⟩
      · simpa [Int.shiftRight_eq_div_pow,W] using Int.shiftRight_trailingZeros_mod_two nz
      · simp only [s,valuation,ite_eq_right nz,Nat.min_eq_right (Nat.le_of_lt small)]
        exact (Int.mul_ediv_cancel' (Int.two_pow_trailingZeros_dvd nz)).symm
  obtain ⟨u,hu,eq⟩ := a
  rw [eq,Int.mul_assoc,factor_shift,odd_cancel hu,← Nat.sub_le_iff_le_add',
    valuation_iff,and_iff_right (Nat.sub_le ..)]

private def barrier (w : Nat) (p q : Row) :=
  let t := min (s w p) (s w q)
  w - valuation w ((b w p*q.a - b w q*p.a) / W t)
private theorem cancel (w : Nat) (p q : Row) (x y : Int) :
    let t := min (s w p) (s w q)
    let f := fun r => valuation w (val w r x y)
    (barrier w p q ≤ valuation w x → min w (f p + (s w q-t)) = min w (f q + (s w p-t))) ∧
      (w ≤ f p → w ≤ f q → barrier w p q ≤ valuation w x) := by
  let t := min (s w p) (s w q)
  let c := (b w p*q.a - b w q*p.a) / W t
  have d (r : Row) (le : t ≤ s w r) : W t ∣ b w r := by
    simpa only [Int.mul_one] using (mul_iff w r t 1).mpr (by omega)
  have eq : W t * c = b w p*q.a - b w q*p.a :=
    Int.mul_ediv_cancel' (Int.dvd_sub
      (Int.dvd_mul_of_dvd_left (d p (Nat.min_le_left ..)))
      (Int.dvd_mul_of_dvd_left (d q (Nat.min_le_right ..))))
  have cross : barrier w p q ≤ valuation w x ↔
      W (t+w) ∣ b w p*val w q x y - b w q*val w p x y := by
    rw [show b w p*val w q x y - b w q*val w p x y = W t * (c*x) by
      rw [← Int.mul_assoc, eq]; unfold val; grind,
      factor_shift,Nat.add_sub_cancel_left]
    change w - valuation w c ≤ valuation w x ↔ _
    by_cases h : W w ∣ c
    · have := (valuation_iff w w c).mpr ⟨Nat.le_refl _,h⟩
      exact iff_of_true (by omega) (Int.dvd_mul_of_dvd_left h)
    · simpa only [b,s,ite_eq_right h,Nat.sub_le_iff_le_add'] using (mul_iff w ⟨0,0,c⟩ w x).symm
  have scale (r : Row) (z : Int) (i : Nat) (hi : i ≤ w) (le : t ≤ s w r) :
      W (t+i) ∣ b w r*z ↔ i ≤ valuation w z+(s w r-t) := by
    have e : i-(s w r-t) ≤ valuation (t+i) z ↔ i-(s w r-t) ≤ valuation w z := by
      rw [valuation_iff,valuation_iff,and_iff_right (by omega),and_iff_right (by omega)]
    rw [mul_iff]; omega
  rw [cross]
  dsimp only
  constructor
  · intro h
    have both (i : Nat) (hi : i ≤ w) :
        i ≤ valuation w (val w p x y)+(s w q-t) ↔ i ≤ valuation w (val w q x y)+(s w p-t) := by
      rw [← scale _ _ i hi (Nat.min_le_right ..),← scale _ _ i hi (Nat.min_le_left ..)]
      exact (shadow (weaken (Nat.add_le_add_left hi t) h)).symm
    exact Nat.le_antisymm
      (Nat.le_min.mpr ⟨Nat.min_le_left ..,(both _ (Nat.min_le_left ..)).mp (Nat.min_le_right ..)⟩)
      (Nat.le_min.mpr ⟨Nat.min_le_left ..,(both _ (Nat.min_le_left ..)).mpr (Nat.min_le_right ..)⟩)
  · intro hp hq
    exact Int.dvd_sub
      ((scale p _ _ (Nat.le_refl _) (Nat.min_le_left ..)).mpr (by omega))
      ((scale q _ _ (Nat.le_refl _) (Nat.min_le_right ..)).mpr (by omega))

/-- 閾値を初めて越えた行だけを保存する。先に入った値は上書きしない。 -/
private def put (a : Array α) (t : Nat) (k : α) := a ++ Array.replicate (t-a.size) k
private theorem put_ok (a : Array α) (t i : Nat) (k d : α) :
    (put a t k)[i]?.getD d = a[i]?.getD (if i<t then k else d) := by
  rw [put,Array.getElem?_append,Array.getElem?_replicate]
  by_cases h : i < a.size
  · simp [h]
  · rw [Array.getElem?_eq_none (by omega),ite_eq_right h]
    split <;> split <;> first | rfl | omega

structure Index where
  width : Nat
  boundary : Array (Row × Option Nat)
  demand : Array Nat
private def pivot (w : Nat) (p q : Row) := if s w p ≤ s w q then p else q
private def zero : Row := ⟨0,0,0⟩
private def scan (w : Nat) (p : Row) (a : Array (Row × Option Nat)) (d : Array Nat) :
    List Row → Index
  | [] => ⟨w, put a (w+1) (p,none), d⟩
  | q::qs => scan w (pivot w p q) (put a (barrier w p q) (p,some q.key))
      (put d (w-s w q) q.key) qs
def compile (w : Nat) (es : List Row) := scan w zero #[] #[] es

/-- 各配列は末尾に追加するだけ。データ行数にかかわらず合計 2w+1 枠以内。 -/
theorem storage (w : Nat) (es : List Row) :
    (compile w es).boundary.size = w+1 ∧ (compile w es).demand.size ≤ w := by
  have size {α : Type} (a : Array α) (t : Nat) (k : α) : (put a t k).size = max a.size t := by
    simp only [put,Array.size_append,Array.size_replicate]; omega
  suffices ∀ p a d, a.size ≤ w → d.size ≤ w →
      (scan w p a d es).boundary.size = w+1 ∧ (scan w p a d es).demand.size ≤ w from
    this zero #[] #[] (Nat.zero_le _) (Nat.zero_le _)
  intro p a d ha hd
  induction es generalizing p a d with
  | nil => simp only [scan,size];omega
  | cons q qs ih =>
    rw [scan]
    apply ih
    · rw [size]; exact Nat.max_le.mpr ⟨ha,Nat.sub_le ..⟩
    · rw [size]; exact Nat.max_le.mpr ⟨hd,Nat.sub_le ..⟩

/-- 境界より前がすべて零なら境界のキーを返す。
そうでなければ、残る精度を最初に越えた行を demand から引く。 -/
def Index.query (ix : Index) (x y : Int) :=
  let w := ix.width
  let (p,fail) := ix.boundary[valuation w x]?.getD (zero,none)
  let i := valuation w (val w p x y)
  if w ≤ i then fail else ix.demand[i-s w p]?
private def bound (w v : Nat) (p : Row) : List Row → Row × Option Nat
  | [] => (p,none)
  | q::qs => if barrier w p q ≤ v then bound w v (pivot w p q) qs else (p,some q.key)
private def need (w i : Nat) : List Row → Option Nat
  | [] => none
  | q::qs => if i < w-s w q then some q.key else need w i qs
private theorem scan_ok (w v : Nat) (le : v ≤ w) (p : Row) (a d) (es : List Row) :
    let ix := scan w p a d es
    ix.width = w ∧ ix.boundary[v]?.getD (zero,none) = a[v]?.getD (bound w v p es) ∧
      ∀ i, ix.demand[i]? = d[i]?.or (need w i es) := by
  induction es generalizing p a d with
  | nil => simp [scan,put_ok,show v<w+1 by omega,bound,need]
  | cons q qs ih =>
    obtain ⟨eq,first,rest⟩ := ih (pivot w p q) (put a (barrier w p q) (p,some q.key))
      (put d (w-s w q) q.key)
    refine ⟨eq,first.trans ?_,fun i => (rest i).trans ?_⟩
    · rw [put_ok,bound]; grind
    · rw [put,Array.getElem?_append,Array.getElem?_replicate,need]
      by_cases h : i < d.size
      · simp [h]
      · rw [Array.getElem?_eq_none (by omega),ite_eq_right h]
        split <;> split <;> first | rfl | omega

private theorem reduce (w : Nat) (x y : Int) (p : Row) (es : List Row) :
    let z := bound w (valuation w x) p es
    let f := fun r => valuation w (val w r x y)
    s w z.1 ≤ s w p ∧ f p = min w (f z.1+(s w p-s w z.1)) ∧
    (w ≤ f p → (if w ≤ f z.1 then z.2 else need w (f z.1-s w z.1) es) = direct w x y es) := by
  let f := fun r => valuation w (val w r x y)
  have lim (q) : f q ≤ w := ((valuation_iff w _ _).mp (Nat.le_refl _)).1
  have same (q : Row) : W w ∣ q.a*x+q.b*y ↔ w ≤ f q := by
    unfold f val b
    rw [valuation_iff,and_iff_right (Nat.le_refl _)]
    split
    · next h =>
      apply shadow
      rw [show q.a*x+q.b*y-(q.a*x+W w*y) = q.b*y-W w*y by grind]
      exact Int.dvd_sub (Int.dvd_mul_of_dvd_left h) (Int.dvd_mul_right ..)
    · rfl
  induction es generalizing p with
  | nil => simp [bound,need,direct]; exact ⟨(Nat.min_eq_right (lim p)).symm,fun h => ite_eq_left h⟩
  | cons q qs ih =>
    simp only [bound,direct,same]
    obtain ⟨yes,no⟩ := cancel w p q x y
    split
    · next h =>
      let a := pivot w p q
      let z := bound w (valuation w x) a qs
      obtain ⟨le,e,ok⟩ := ih a
      have eq : s w z.1 ≤ s w p ∧ f p = min w (f z.1+(s w p-s w z.1)) ∧
          f q = min w (f z.1+(s w q-s w z.1)) := by
        have rel : min w (f p + (s w q-min (s w p) (s w q))) =
            min w (f q + (s w p-min (s w p) (s w q))) := yes h
        change f a = min w (f z.1+(s w a-s w z.1)) at e
        change s w z.1 ≤ s w a at le
        have := lim p
        have := lim q
        unfold a pivot at le e
        split at le <;> rename_i test <;> simp [test] at e <;> omega
      refine ⟨eq.1,eq.2.1,?_⟩
      intro hp
      change w ≤ f p at hp
      have sq : s w z.1 ≤ s w q := Nat.le_trans le (by unfold a pivot; split <;> omega)
      have sp : s w p ≤ w := ((valuation_iff w _ p.b).mp (Nat.le_refl _)).1
      change (if w ≤ f z.1 then z.2 else need w (f z.1-s w z.1) (q::qs)) = _
      by_cases pass : w ≤ f q
      · rw [ite_eq_left pass,need,ite_eq_right (by omega : ¬ f z.1 - s w z.1 < w - s w q)]
        apply ok
        change w ≤ f a
        unfold a pivot; split <;> assumption
      · rw [ite_eq_right pass,ite_eq_right (by omega),need,ite_eq_left (by omega)]
    · next h =>
      have := lim p
      refine ⟨Nat.le_refl _,by simp; exact (Nat.min_eq_right this).symm,?_⟩
      intro hp
      exact (ite_eq_left hp).trans (ite_eq_right (mt (no hp) h)).symm

theorem query_ok (w : Nat) (es : List Row) (x y : Int) :
    (compile w es).query x y = direct w x y es := by
  obtain ⟨eq,first,rest⟩ := scan_ok w (valuation w x)
    ((valuation_iff ..).mp (Nat.le_refl _)).1 zero #[] #[] es
  unfold Index.query compile
  simp only [eq,first]
  simp only [rest,Array.getElem?_empty,Option.getD_none,Option.none_or]
  apply (reduce w x y zero es).2.2
  rw [valuation_iff]
  simp [val,zero,b]
end Dyadic.Orbit.PairRows

-- CayleyHamilton
namespace Dyadic.Orbit.CH
open Lean.Grind
/-! ## 可換環上の Cayley–Hamilton
E を時刻の 1 シフトとする。行列式 det(EI−A) を数列に直接作用させる。
系列環や随伴行列を構成しなくても、列の交代性と軌道の更新式から零になる。
この節だけ独立に読める。実行時の探索は行列式を計算しない。
-/
variable {R : Type v} [CommRing R]
abbrev Signal (R : Type v) := Nat → R
abbrev Matrix (R : Type v) := Nat → Nat → R
private def cell (A : Matrix R) (i j : Nat) (x : Signal R) (k : Nat) :=
  (if i=j then x (k+1) else 0) - A i j * x k

/-- 既に通過した列を l に残し、次の列を除いた小行列を一つずつ渡す。 -/
private def expand (f : Nat → List Nat → R) (l : List Nat) : List Nat → R
  | [] => 0
  | j::u => f j (l++u) - expand f (l++[j]) u
def determinant (A : Matrix R) : Nat → List Nat → Signal R → R
  | 0, _, x => x 0
  | n+1, js, x => expand (fun j t => determinant A n t (cell A n j x)) [] js
private theorem expand_zero {f : Nat → List Nat → R} (l js : List Nat)
    (z : ∀ j ∈ js, ∀ t, f j t = 0) : expand f l js = 0 := by
  induction js generalizing l with
  | nil => rfl
  | cons j u ih =>
    rw [expand,z j (by simp),ih _ (fun a h => z _ (by simp [h]))]
    grind
private theorem alternate (A : Matrix R) (n : Nat) (l u : List Nat) (a b : Nat) (x : Signal R) :
    let d := determinant A n (l++a::b::u) x
    let e := determinant A n (l++b::a::u) x
    l.length+u.length+2=n → d+e=0 ∧ (a=b → d=0) := by
  induction n generalizing l u x with
  | zero => dsimp only; omega
  | succ n ih =>
    let f := fun j t => determinant A n t (cell A n j x)
    have rest (pre v : List Nat) (h : l.length+pre.length+v.length+2=n+1) :
        expand f (l++a::b::pre) v + expand f (l++b::a::pre) v = 0 ∧
        (a=b → expand f (l++a::b::pre) v = 0) := by
      induction v generalizing pre with
      | nil => simp [expand, AddCommMonoid.add_zero]
      | cons j v hrec =>
        simp only [List.length_cons] at h
        have m := ih l (pre++v) (cell A n j x) (by simp; omega)
        have r := hrec (pre++[j]) (by simp; omega)
        simp only [expand,List.append_assoc,List.cons_append,f]
        unfold f at r
        grind
    have aux (p s : List Nat) (h : p++s=l) (sz : l.length+u.length+2=n+1) :
        expand f p (s++a::b::u) + expand f p (s++b::a::u) = 0 ∧
        (a=b → expand f p (s++a::b::u) = 0) := by
      induction s generalizing p with
      | nil =>
        simp only [List.append_nil] at h
        subst p
        have r := rest [] u (by simp; omega)
        simp only [List.nil_append,expand,List.append_assoc,List.cons_append]
        grind
      | cons j s hrec =>
        have len := congrArg List.length h
        simp at len
        have m := ih (p++s) u (cell A n j x) (by simp;omega)
        have r := hrec (p++[j]) (by simpa using h)
        simp only [List.cons_append,expand,← List.append_assoc]
        unfold f at *
        grind
    exact aux [] l rfl

private theorem repeated (A : Matrix R) (n : Nat) (x : Signal R) (l m u : List Nat)
    (j : Nat) (len : l.length+m.length+u.length+2=n) :
    determinant A n (l++j::(m++j::u)) x = 0 := by
  induction m generalizing l with
  | nil => exact (alternate A n l u j j x (by simp at len;omega)).2 rfl
  | cons b m ih =>
    simp at len
    have e := (alternate A n l (m++j::u) j b x (by simp;omega)).1
    have z := ih (l++[b]) (by simp;omega)
    simp only [List.append_assoc,List.cons_append,List.nil_append] at z ⊢
    rw [z] at e
    exact (AddCommMonoid.add_zero _).symm.trans e
private theorem cell_comm (A : Matrix R) (i j p q : Nat) (x : Signal R) :
    cell A i j (cell A p q x) = cell A p q (cell A i j x) := by
  funext k
  unfold cell
  by_cases a : i=j <;> by_cases b : p=q <;> simp only [a,b,ite_true,ite_false] <;> grind
private theorem cell_sum (A : Matrix R) (i j : Nat) (v : Nat → Signal R) (m t : Nat) :
    sumM (fun k => cell A i j (v k) t) m = cell A i j (fun u => sumM (fun k => v k u) m) t := by
  induction m with
  | zero => simp only [cell,sumM]; grind
  | succ m ih =>
    rw [sumM,ih]
    simp only [cell,sumM]
    split <;> grind
private theorem det_linear (A : Matrix R) (n : Nat) (js : List Nat) (x y : Signal R) (a : R) :
    determinant A n js (fun i => x i+a*y i) = determinant A n js x + a * determinant A n js y := by
  induction n generalizing js x y with
  | zero => rfl
  | succ n ih =>
    have step (j : Nat) :
        cell A n j (fun i => x i+a*y i) = fun i => cell A n j x i + a*cell A n j y i := by
      funext k; unfold cell; split <;> grind
    simp only [determinant,step,ih]
    generalize ([] : List Nat) = p
    induction js generalizing p with
    | nil => simp only [expand];grind
    | cons j js h => rw [expand,expand,expand,h];grind

private theorem det_zero (A : Matrix R) (n : Nat) (js : List Nat) :
    determinant A n js (fun _ => 0) = 0 := by
  have h := det_linear A n js (fun _ => 0) (fun _ => 0) 1
  simp only [Semiring.one_mul,AddCommMonoid.add_zero] at h
  grind
private theorem det_sum (A : Matrix R) (n : Nat) (js : List Nat) (v : Nat → Signal R) (m : Nat) :
    sumM (fun j => determinant A n js (v j)) m =
      determinant A n js (fun k => sumM (fun j => v j k) m) := by
  induction m with
  | zero => exact (det_zero ..).symm
  | succ m ih =>
    have e := det_linear A n js (fun k => sumM (fun j => v j k) m) (v m) 1
    simp only [Semiring.one_mul] at e
    rw [sumM,ih,← e];rfl
private theorem sum_vanish (v : Nat → R) (m : Nat) (z : ∀ j, j<m → v j=0) : sumM v m = 0 := by
  induction m with
  | zero => rfl
  | succ m ih => rw [sumM,z m (by omega),ih (fun j h => z j (by omega)),AddCommMonoid.add_zero]
private theorem sum_sub (v u : Nat → R) (m : Nat) :
    sumM (fun j => v j-u j) m = sumM v m - sumM u m := by
  induction m with
  | zero => simp only [sumM];grind
  | succ m ih => rw [sumM,sumM,sumM,ih];grind
private def Kernel (A : Matrix R) (n m : Nat) (v : Nat → Signal R) :=
  ∀ i, i<n → ∀ t, sumM (fun j => cell A i j (v j) t) m = 0

/-- 一列を変化させた余因子展開。可変列を使う項では軌道の式が直接消える。 -/
private theorem eliminate (A : Matrix R) (n m : Nat) (v : Nat → Signal R)
    (ok : Kernel A n m v) (l u : List Nat) (len : l.length+u.length+1=n) :
    sumM (fun j => determinant A n (l++j::u) (v j)) m = 0 := by
  induction n generalizing l u v with
  | zero => omega
  | succ n ih =>
    let f := fun j i t => determinant A n t (cell A n i (v j))
    have fixed (p s : List Nat) (i : Nat) (h : p.length+s.length+1=n) :
        sumM (fun j => f j i (p++j::s)) m = 0 := by
      apply ih _ _ _ _ h
      intro a ha k
      simp only [cell_comm A a _ n i]
      rw [cell_sum]
      have z : (fun t => sumM (fun j => cell A a j (v j) t) m) = fun _ => 0 :=
        funext (ok a (by omega))
      rw [z]; simp only [cell];grind
    have after (p t : List Nat) (h : l.length+p.length+t.length=n) :
        sumM (fun j => expand (f j) (l++j::p) t) m = 0 := by
      induction t generalizing p with
      | nil => exact sum_vanish _ _ (fun _ _ => rfl)
      | cons i t hr =>
        simp only [List.length_cons] at h
        simp only [expand,List.append_assoc,List.cons_append]
        rw [sum_sub, fixed l (p++t) i (by simp;omega),hr (p++[i]) (by simp;omega)]
        grind
    have before (p s : List Nat) (h : p++s=l) :
        sumM (fun j => expand (f j) p (s++j::u)) m = 0 := by
      induction s generalizing p with
      | nil =>
        rw [List.append_nil] at h
        subst p
        simp only [List.nil_append,expand]
        rw [sum_sub,after [] u (by simp;omega)]
        unfold f
        rw [det_sum]
        have e : (fun t => sumM (fun j => cell A n j (v j) t) m) = fun _ => 0 :=
          funext (ok n (by omega))
        rw [e,det_zero];grind
      | cons i s hr =>
        have sz := congrArg List.length h
        simp at sz
        simp only [List.cons_append,expand,← List.append_assoc]
        rw [sum_sub,fixed (p++s) u i (by simp;omega),hr (p++[i]) (by simpa using h)]
        grind
    exact before [] l rfl

private def order (n : Nat) := (List.range n).reverse
private theorem empty_prefix (A : Matrix R) (n : Nat) (t : List Nat) (x : Signal R)
    (z : ∀ i, i≤n → x i=0) : determinant A n t x = 0 := by
  induction n generalizing t x with
  | zero => exact z _ (Nat.le_refl _)
  | succ n ih =>
    rw [determinant]
    apply expand_zero
    intro j _ u
    apply ih
    intro i le
    rw [cell,z _ (by omega),z _ (by omega)]
    grind

private theorem monic (A : Matrix R) (n : Nat) (x : Signal R) (z : ∀ i, i<n → x i=0) :
    determinant A n (order n) x = x n := by
  induction n generalizing x with
  | zero => rfl
  | succ n ih =>
    have tail :
        expand (fun j t => determinant A n t (cell A n j x)) [n] (order n) = 0 := by
      apply expand_zero
      intro j hj t
      have lt : j<n := by simpa [order] using hj
      apply empty_prefix
      intro i hi
      rw [cell,ite_eq_right (by omega),z i (by omega)]
      grind
    rw [determinant,show order (n+1) = n::order n by simp [order,List.range_succ],
      expand,List.nil_append,List.nil_append,tail,ih,cell,ite_eq_left rfl,z n (by omega)]
    · grind
    · intro i hi
      rw [cell,z _ (by omega),z _ (by omega)]
      grind

/-- 特性多項式の低次係数の符号を反転したもの。 -/
def recurrence (A : Matrix R) (n j : Nat) :=
  -determinant A n (order n) (fun i => if i=j then 1 else 0)
private theorem extract (A : Matrix R) (n : Nat) (x : Signal R)
    (z : determinant A n (order n) x = 0) : x n = sumM (fun i => recurrence A n i*x i) n := by
  let y := fun m i => if i<m then 0 else x i
  have aux (m : Nat) :
      determinant A n (order n) (y m) = sumM (fun i => recurrence A n i*x i) m := by
    induction m with
    | zero => simpa [y,sumM] using z
    | succ m ih =>
      let b := fun i => if i=m then (1:R) else 0
      have e : y (m+1) = fun i => y m i + (-x m)*b i := by
        funext i; unfold y b; grind
      rw [e,det_linear,ih,sumM,recurrence]
      unfold b
      grind
  rw [← aux,monic _ _ _ (by intro i hi; simp [y,hi])]
  simp [y]

private theorem sum_at (i n : Nat) (v : Nat → R) (inside : i<n)
    (off : ∀ j, j<n → i≠j → v j=0) : sumM v n = v i := by
  induction n with
  | zero => omega
  | succ n ih =>
    rw [sumM]
    by_cases e : i=n
    · rw [sum_vanish v n (fun j lt => off j (by omega) (by omega)),e,AddCommMonoid.zero_add]
    · rw [off n (by omega) e,ih (by omega) (fun j lt => off j (by omega)),AddCommMonoid.add_zero]

/-- 任意の可換環、任意の軌道について同じ n 個の係数で足りる。 -/
theorem cayley_hamilton (n : Nat) (A : Matrix R) (v : Nat → Signal R)
    (step : ∀ i, i<n → ∀ t, v i (t+1) = sumM (fun j => A i j * v j t) n)
    (k i : Nat) (lt : i<n) : v i (k+n) = sumM (fun j => recurrence A n j * v i (k+j)) n := by
  let x := fun j t => v j (k+t)
  have kernel : Kernel A n n x := by
    intro p hp t
    simp only [cell,x]
    rw [sum_sub,sum_at p n _ hp (fun j _ h => ite_eq_right h),ite_eq_left rfl,
      ← Nat.add_assoc,step _ hp,AddCommGroup.sub_self]
  obtain ⟨l,u,e⟩ := List.append_of_mem (show i ∈ order n by simpa [order])
  have len : l.length+u.length+1=n := by
    have sz := congrArg List.length e
    simp [order] at sz
    omega
  apply extract A n (x i)
  have z := eliminate A n n x kernel l u len
  have off (j : Nat) (hj : j<n) (ne : i≠j) :
      determinant A n (l++j::u) (x j) = 0 := by
    have mem : j ∈ l++i::u := by rw [← e];simpa [order]
    rcases List.mem_append.mp mem with a|b
    · obtain ⟨p,s,h⟩ := List.append_of_mem a
      rw [h,List.append_assoc,List.cons_append]
      rw [h,List.length_append,List.length_cons] at len
      exact repeated A n _ _ _ _ _ (by omega)
    · obtain ⟨p,s,h⟩ := List.append_of_mem ((List.mem_cons.mp b).resolve_left (Ne.symm ne))
      rw [h]
      rw [h,List.length_append,List.length_cons] at len
      exact repeated A n _ _ _ _ _ (by omega)
  rw [sum_at i _ _ lt off,← e] at z
  exact z

theorem observed_recurrence (n : Nat) (A : Matrix R) (v : Nat → Signal R)
    (step : ∀ i, i<n → ∀ t, v i (t+1) = sumM (fun j => A i j * v j t) n)
    (h : Nat → R) (k : Nat) :
    sumM (fun i => h i*v i (k+n)) n =
      sumM (fun j => recurrence A n j * sumM (fun i => h i*v i (k+j)) n) n := by
  have aux (m : Nat) (le : m≤n) :
      sumM (fun i => h i*v i (k+n)) m =
      sumM (fun j => recurrence A n j * sumM (fun i => h i*v i (k+j)) m) n := by
    induction m with
    | zero =>
      symm
      apply sum_vanish
      intro j _
      rw [sumM];grind
    | succ m ih =>
      rw [sumM,ih (by omega),cayley_hamilton n A v step k m le]
      suffices ∀ p, sumM (fun j => recurrence A n j * sumM (fun i => h i*v i (k+j)) m) p +
          h m * sumM (fun j => recurrence A n j * v m (k+j)) p =
          sumM (fun j => recurrence A n j * sumM (fun i => h i*v i (k+j)) (m+1)) p from this n
      intro p
      induction p with
      | zero => simp only [sumM];grind
      | succ p recP =>
        simp only [sumM] at recP ⊢
        grind only
  exact aux n (Nat.le_refl _)
end Dyadic.Orbit.CH

-- Dispatch
namespace Dyadic.Orbit.Dispatch
/-! ## 配送表の遅延削除
live は現在の必要集合、marks は次に調べる候補。削除では live だけを
更新し、訪問時に残った印を消す。1 回の操作は単一の状態を参照する。
-/
structure State where
  live : Nat := 0
  marks : Nat := 0
  deriving Repr, DecidableEq
def Covers (s : State) := ∀ i, s.live.testBit i = true → s.marks.testBit i = true
theorem empty : Covers {} := by simp [Covers]

inductive Op where | post | remove | visit
  deriving Repr
structure Edit (n : Nat) where
  op : Op
  index : Fin n
  deriving Repr
structure Result where
  state : State
  fresh : Nat := 0
  stale : Nat := 0
  real : Nat := 0
  deriving Repr, DecidableEq
private def set (mask i : Nat) (b : Bool) :=
  if mask.testBit i = b then mask else mask ^^^ 2^i
private theorem bit (m i j : Nat) (b : Bool) :
    (set m i b).testBit j = if i=j then b else m.testBit j := by
  by_cases h : i=j
  · subst j; cases e : m.testBit i <;> cases b <;> simp [set,e]
  · simp [set, h, apply_ite (fun x : Nat => x.testBit j)]
variable {n : Nat}
def step (s : State) (e : Edit n) : Result :=
  let i := e.index.val
  match e.op with
  | .post => { state := ⟨set s.live i true,set s.marks i true⟩
               fresh := if s.marks.testBit i then 0 else 1 }
  | .remove => { state := ⟨set s.live i false,s.marks⟩ }
  | .visit =>
    if !s.marks.testBit i then { state := s }
    else if s.live.testBit i then { state := s, real := 1 }
    else { state := ⟨s.live,set s.marks i false⟩, stale := 1 }

theorem covers_step {s : State} (ok : Covers s) (e : Edit n) : Covers (step s e).state := by
  obtain ⟨op,i⟩ := e
  intro j
  have := ok j
  cases op <;> cases a : s.live.testBit i <;> cases b : s.marks.testBit i <;> simp [step,a,b,bit] <;> grind
theorem visit_spec {s : State} (ok : Covers s) (i : Fin n) :
    let e := step s ⟨.visit,i⟩
    (e.real = 1 ↔ s.live.testBit i = true) ∧
    (e.stale = 1 ↔ s.marks.testBit i = true ∧ s.live.testBit i = false) := by
  have := ok i
  cases a : s.live.testBit i <;> cases b : s.marks.testBit i <;> simp [step,a,b] <;> grind
def weight (m : Nat) : Nat → Nat
  | 0 => 0
  | n+1 => weight m n + (m.testBit n).toNat
private theorem change_weight (m i n : Nat) (b : Bool) :
    weight (set m i b) n + (if i<n then (m.testBit i).toNat else 0) =
      weight m n + (if i<n then b.toNat else 0) := by
  induction n with
  | zero => simp [weight]
  | succ n ih =>
    rw [weight,weight,bit]
    by_cases h : i=n
    · subst i; simp at ih ⊢; omega
    · by_cases e : i<n
      · simp [e,h,show i<n+1 by omega] at *; omega
      · simp [e,h,show ¬i<n+1 by omega] at *; exact ih

def run (s : State) : List (Edit n) → Result
  | [] => { state := s }
  | e::es =>
    let a := step s e
    let b := run a.state es
    ⟨b.state,a.fresh+b.fresh,a.stale+b.stale,a.real+b.real⟩
def postings : List (Edit n) → Nat
  | [] => 0
  | e::es => (match e.op with | .post => 1 | _ => 0) + postings es
theorem exact_potential (s : State) (es : List (Edit n)) :
    let a := run s es
    weight a.state.marks n + a.stale = weight s.marks n + a.fresh ∧
      a.fresh ≤ postings es ∧ (Covers s → Covers a.state) := by
  have one (s : State) (e : Edit n) :
      let a := step s e
      weight a.state.marks n + a.stale = weight s.marks n + a.fresh ∧
      a.fresh ≤ (match e.op with | .post => 1 | _ => 0) := by
    obtain ⟨op,i⟩ := e
    have add := change_weight s.marks i n true
    have del := change_weight s.marks i n false
    cases op <;> cases h : s.marks.testBit i <;> cases l : s.live.testBit i <;>
      simp [step,h,l,i.isLt] at * <;> omega
  induction es generalizing s with
  | nil => exact ⟨rfl,Nat.le_refl _,id⟩
  | cons e es ih =>
    obtain ⟨a,b⟩ := one s e
    obtain ⟨u,v,z⟩ := ih (step s e).state
    exact ⟨by simp only [run]; omega,Nat.add_le_add b v,fun h => z (covers_step h e)⟩

theorem stale_bound (s : State) (es : List (Edit n)) :
    (run s es).stale ≤ weight s.marks n + postings es := by
  obtain ⟨a,b,_⟩ := exact_potential s es
  omega
theorem dispatch_charge (s : State) (es : List (Edit n)) {fixed c work : Nat}
    (meter : work ≤ c*(fixed+(run s es).real+(run s es).stale)) :
    work ≤ c*(fixed+(run s es).real+weight s.marks n+(run s es).fresh) := by
  apply Nat.le_trans meter
  exact Nat.mul_le_mul_left c (by have := (exact_potential s es).1; omega)
theorem per_boundary (s : State) (es : List (Edit n)) {fixed c work a boundaries : Nat}
    (meter : work ≤ c*(fixed+(run s es).real+(run s es).stale))
    (paid : fixed+(run s es).real+weight s.marks n+(run s es).fresh ≤ a*boundaries) :
    work ≤ (c*a)*boundaries := by
  rw [Nat.mul_assoc]
  exact Nat.le_trans (dispatch_charge s es meter) (Nat.mul_le_mul_left c paid)

/-- start から右の印を一度に探す。候補がなければ n。 -/
def next (s : State) (start n : Nat) :=
  start + valuation (n-start) ((s.marks >>> start : Nat) : Int)
theorem next_spec (s : State) (start n : Nat) (le : start ≤ n) :
    let j := next s start n
    start ≤ j ∧ j ≤ n ∧ (j < n → s.marks.testBit j = true) ∧
      ∀ i, start ≤ i → i < j → s.marks.testBit i = false := by
  let x := s.marks >>> start
  let k := valuation (n-start) x
  have h := (valuation_iff (n-start) k x).mp (Nat.le_refl _)
  have d : 2^k ∣ x := by
    rw [← Int.ofNat_dvd, Int.natCast_pow]
    exact h.2
  obtain ⟨u,hu⟩ := d
  change start ≤ start+k ∧ start+k ≤ n ∧ _ ∧ _
  refine ⟨by omega, by omega, ?_, ?_⟩
  · intro lt
    have odd : u.testBit 0 = true := by
      cases e : u.testBit 0 with
      | true => rfl
      | false =>
        have du := Nat.dvd_of_mod_eq_zero (Nat.mod_two_eq_zero_iff_testBit_zero.mpr e)
        have large : 2^(k+1) ∣ x := by
          rw [hu,Nat.pow_succ]
          exact Nat.mul_dvd_mul (Nat.dvd_refl _) du
        have bad := (valuation_iff (n-start) (k+1) x).mpr
          ⟨by change start+k<n at lt; omega,by
            have z := Int.ofNat_dvd.mpr large
            rw [Int.natCast_pow] at z
            exact z⟩
        exact False.elim (Nat.not_succ_le_self _ bad)
    change s.marks.testBit (start+k) = _
    rw [← Nat.testBit_shiftRight, show s.marks >>> start = _ from hu,Nat.testBit_two_pow_mul]
    simp [odd]
  · intro i lo hi
    change i < start+k at hi
    obtain ⟨j,rfl⟩ := Nat.le.dest lo
    rw [← Nat.testBit_shiftRight, show s.marks >>> start = _ from hu,Nat.testBit_two_pow_mul]
    simp [show ¬j≥k by omega]

theorem safe_skip {s : State} (ok : Covers s) {start n i : Nat} (le : start ≤ n)
    (lo : start ≤ i) (hi : i < next s start n) : s.live.testBit i = false := by
  have no := (next_spec s start n le).2.2.2 i lo hi
  cases h : s.live.testBit i with
  | false => rfl
  | true => exact False.elim (by have := ok i h; simp_all)
end Dyadic.Orbit.Dispatch

-- Floor sums and comparisons
namespace DyadicFloorSum

/-- Sum the floors on the half-open interval [0,n). -/
def spec : Nat → Nat → Nat → Nat → Nat
  | 0, _, _, _ => 0
  | n+1, m, a, b => spec n m a b + (a*n+b)/m

def triangle (n : Nat) : Nat := n*(n-1)/2

theorem triangle_succ (n : Nat) : triangle (n+1) = triangle n + n := by
  cases n with
  | zero => decide
  | succ k =>
    have h : (k+1+1)*(k+1) = (k+1)*k + (k+1)*2 := by
      rw [Nat.mul_comm (k+1+1), show k+1+1 = k+2 by omega, Nat.mul_add]
    simp only [triangle, Nat.add_sub_cancel]
    rw [h, Nat.add_mul_div_right _ _ (by decide)]

private theorem prepend (n m a b : Nat) :
    spec (n+1) m a b = b/m + spec n m a (b+a) := by
  induction n with
  | zero => simp [spec]
  | succ n ih =>
    rw [spec, ih, spec]
    rw [Nat.mul_succ]
    ac_rfl

private theorem addIntercept (n a b m : Nat) (hm : 0 < m) :
    spec n m a (b+m) = spec n m a b + n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [spec, spec, ih, ← Nat.add_assoc (a*n) b m, Nat.add_div_right _ hm]
    omega

private theorem stripTerm (m a b i : Nat) (hm : 0 < m) :
    (a*i+b)/m = ((a%m)*i + b%m)/m + (a/m)*i + b/m := by
  have h : a*i+b = ((a%m)*i+b%m) + ((a/m)*i+b/m)*m := calc
    a*i+b = (a%m+(a/m)*m)*i+(b%m+(b/m)*m) := by
      rw [Nat.mod_add_div' a m, Nat.mod_add_div' b m]
    _ = _ := by
      simp only [Nat.add_mul]
      ac_rfl
  rw [h, Nat.add_mul_div_right _ _ hm, Nat.add_assoc]

theorem strip (n m a b : Nat) (hm : 0 < m) :
    spec n m a b = triangle n * (a/m) + n*(b/m) + spec n m (a%m) (b%m) := by
  induction n with
  | zero => simp [spec, triangle]
  | succ n ih =>
    simp only [spec, ih, triangle_succ, Nat.add_mul, Nat.succ_mul]
    rw [stripTerm m a b n hm, Nat.mul_comm (a/m) n]
    ac_rfl

/-- The normalized lattice rectangle transposes. The one-step proof
compares quotient and remainder before/after extending the input by one. -/
theorem transpose (n m a b : Nat) (hm : 0 < m) (ha : a < m) (hb : b < m) :
    spec n m a b = spec ((a*n+b)/m) a m ((a*n+b)%m) := by
  by_cases az : a = 0
  · subst a
    simp only [Nat.zero_mul, Nat.zero_add, Nat.div_eq_of_lt hb]
    induction n with
    | zero => rfl
    | succ n ih =>
      simp [spec, Nat.div_eq_of_lt hb, ih]
  have ap : 0 < a := by omega
  induction n with
  | zero => simp [spec, Nat.div_eq_of_lt hb]
  | succ n ih =>
    let t := a*n+b
    let q := t/m
    let r := t%m
    have decomp : r + m*q = t := Nat.mod_add_div t m
    have rlt : r < m := Nat.mod_lt t hm
    have tnext : a*(n+1)+b = (r+a)+m*q := by
      rw [Nat.mul_succ]
      have decomp' : r + m*q = a*n+b := decomp
      omega
    have qnext : (a*(n+1)+b)/m = (r+a)/m+q := by
      rw [tnext, Nat.add_mul_div_left _ _ hm]
    have rnext : (a*(n+1)+b)%m = (r+a)%m := by
      rw [tnext, Nat.add_mul_mod_self_left]
    change spec n m a b + q = spec ((a*(n+1)+b)/m) a m ((a*(n+1)+b)%m)
    rw [ih, qnext, rnext]
    change spec q a m r + q = spec ((r+a)/m+q) a m ((r+a)%m)
    by_cases h : r+a < m
    · rw [Nat.div_eq_of_lt h, Nat.mod_eq_of_lt h, Nat.zero_add, addIntercept q m r a ap]
    · have le : m ≤ r+a := by omega
      have lt : r+a-m < m := by omega
      have lt' : r+a-m < a := by omega
      have dq : (r+a)/m = 1 := by
        rw [Nat.div_eq_sub_div hm le, Nat.div_eq_of_lt lt]
      have mr : (r+a)%m = r+a-m := by
        rw [Nat.mod_eq_sub_mul_div, dq, Nat.mul_one]
      rw [dq, mr, Nat.add_comm 1 q, prepend, Nat.div_eq_of_lt lt', Nat.zero_add]
      have same : r+a-m+m = r+a := by omega
      rw [same, addIntercept q m r a ap]

/-- Two surviving Euclidean rounds at least halve the starting modulus. -/
theorem two_steps_half {m a : Nat} (positive : 0 < a) (smaller : a < m) :
    m % a ≤ m/2 := by
  by_cases small : a ≤ m/2
  · exact Nat.le_trans (Nat.le_of_lt (Nat.mod_lt m positive)) small
  · have le : a ≤ m := Nat.le_of_lt smaller
    have residue : m-a < a := by omega
    rw [Nat.mod_eq_sub_mod le, Nat.mod_eq_of_lt residue]
    omega

/-- Quotient stripping followed by transposition, with decreasing modulus. -/
def euclid (n m a b : Nat) : Nat :=
  if 0 < m then
    let a0 := a%m
    let b0 := b%m
    let base := triangle n * (a/m) + n*(b/m)
    let t := a0*n+b0
    if t < m then base else base+euclid (t/m) a0 m (t%m)
  else 0
termination_by m
decreasing_by exact Nat.mod_lt a ‹0 < m›

private theorem below (n m a b : Nat) (h : a*n+b < m) : spec n m a b = 0 := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have hs : a*n+b < m := by rw [Nat.mul_succ] at h; omega
    rw [spec, ih hs, Nat.div_eq_of_lt hs]

theorem exact (n m a b : Nat) (hm : 0 < m) : euclid n m a b = spec n m a b := by
  rw [euclid]
  simp only [ite_eq_left hm]
  rw [strip n m a b hm]
  split
  · rename_i h
    rw [below _ _ _ _ h, Nat.add_zero]
  · rename_i h
    have ap : 0 < a%m := by
      by_cases az : a%m = 0
      · have rb := Nat.mod_lt b hm
        simp only [az, Nat.zero_mul, Nat.zero_add] at h
        contradiction
      · omega
    rw [exact _ _ _ _ ap, transpose n m (a%m) (b%m) hm (Nat.mod_lt a hm) (Nat.mod_lt b hm)]
termination_by m
decreasing_by exact Nat.mod_lt a hm

end DyadicFloorSum


namespace OrderedWordFloor

/-- For positive modulus, one comparison equals a signed difference of floors. -/
theorem indicator_eq_floors (x y m : Int) (hm : 0 < m) :
    (if x % m < y % m then 1 else 0 : Int) =
      x / m - y / m - (x - y) / m := by
  have hm0 : m ≠ 0 := by omega
  have hx0 := Int.emod_nonneg x hm0
  have hy0 := Int.emod_nonneg y hm0
  have hx1 := Int.emod_lt_of_pos x hm
  have hy1 := Int.emod_lt_of_pos y hm
  have split : x - y = (x % m - y % m) + (x / m - y / m) * m := by
    rw [Int.sub_mul]
    have hx := Int.emod_add_ediv_mul x m
    have hy := Int.emod_add_ediv_mul y m
    omega
  have qsplit : (x - y) / m = (x % m - y % m) / m + (x / m - y / m) := by
    rw [split, Int.add_mul_ediv_right _ _ hm0]
  rw [qsplit]
  split
  · rename_i h
    have hneg : (x % m - y % m) / m = -1 :=
      Int.ediv_eq_neg_one_of_neg_of_le (by omega) (by omega)
    rw [hneg]
    omega
  · rename_i h
    have hzero : (x % m - y % m) / m = 0 :=
      Int.ediv_eq_zero_of_lt (by omega) (by omega)
    rw [hzero]
    omega

def prefixSum (f : Nat → Int) : Nat → Int
  | 0 => 0
  | n+1 => prefixSum f n + f n

/-- The identity may be summed over any finite prefix, not only affine words. -/
theorem prefix_eq_floors (x y : Nat → Int) (m : Int) (hm : 0 < m) (n : Nat) :
    prefixSum (fun k => if x k % m < y k % m then 1 else 0) n =
      prefixSum (fun k => x k / m) n - prefixSum (fun k => y k / m) n -
        prefixSum (fun k => (x k - y k) / m) n := by
  induction n with
  | zero => simp [prefixSum]
  | succ n ih =>
    simp only [prefixSum]
    rw [ih, indicator_eq_floors _ _ _ hm]
    omega

end OrderedWordFloor

/-! # First events and finite prefix counts for moving words

The intercept and slope of each observed word may vary independently.
An order comparison is reduced to integer floors, then summed without
enumerating wrapping ranks. Signed order is the same after sign bias;
a weak order uses a reversed strict order with opposite polarity.
-/

namespace SodsMovingWord

structure Word where
  seed : Nat
  slope : Nat
  deriving DecidableEq

def Word.lift (x : Word) (k : Nat) : Nat := x.slope*k+x.seed

def Word.value (x : Word) (m k : Nat) : Nat := x.lift k % m

def Word.normalize (x : Word) (m bias : Nat) : Word :=
  ⟨(x.seed+bias)%m, x.slope%m⟩

theorem normalized_value (x : Word) (m bias k : Nat) :
    (x.normalize m bias).value m k = (x.value m k+bias)%m := by
  unfold Word.normalize Word.value Word.lift
  rw [Nat.add_mod_mod, Nat.mod_add_mod]
  rw [← Nat.mod_add_mod ((x.slope % m)*k) m (x.seed+bias)]
  rw [Nat.mod_mul_mod, Nat.mod_add_mod, Nat.add_assoc]

def signedDecode (half word : Nat) : Int :=
  if word < half then word else (word : Int) - (2*half : Nat)

theorem signed_bias {half word : Nat} (inside : word < 2*half) :
    (((word+half) % (2*half) : Nat) : Int) = signedDecode half word + (half : Int) := by
  by_cases low : word < half
  · have fits : word+half < 2*half := by omega
    simp [signedDecode, low, Nat.mod_eq_of_lt fits]
  · have carry : 2*half ≤ word+half := by omega
    have fits : word+half-2*half < 2*half := by omega
    rw [Nat.mod_eq_sub_mod carry, Nat.mod_eq_of_lt fits, signedDecode, ite_eq_right low, Int.ofNat_sub carry]
    simp [Int.natCast_add] <;> omega

/-- The usual machine sign-bit XOR is exactly the modular bias. -/
theorem bias_xor (bits x : Nat) (inside : x < 2*2^bits) :
    x ^^^ (2^bits) = (x+2^bits) % (2*2^bits) := by
  let half := 2^bits
  change x ^^^ half = (x+half) % (2*half)
  change x < 2*half at inside
  have positive : 0 < half := Nat.two_pow_pos _
  have low : (x ^^^ half)%half = x%half := by
    dsimp [half]
    rw [Nat.xor_mod_two_pow, Nat.mod_self, Nat.xor_zero]
  have high : (x ^^^ half)/half = (x/half) ^^^ 1 := by
    dsimp [half]
    rw [Nat.xor_div_two_pow, Nat.div_self positive]
  have splitWord := Nat.mod_add_div (x ^^^ half) half
  rw [low, high] at splitWord
  by_cases lower : x < half
  · rw [Nat.mod_eq_of_lt (by omega : x+half < 2*half)]
    simp only [Nat.div_eq_of_lt lower, Nat.mod_eq_of_lt lower, Nat.zero_xor, Nat.mul_one] at splitWord
    exact splitWord.symm
  · have above : half ≤ x := by omega
    have rem : x-half < half := by omega
    have divOne : x/half = 1 := by
      rw [Nat.div_eq_sub_div positive above, Nat.div_eq_of_lt rem]
    have remainder : x%half = x-half := by
      rw [Nat.mod_eq_sub_mod above, Nat.mod_eq_of_lt rem]
    simp only [divOne, Nat.xor_self, Nat.mul_zero, Nat.add_zero, remainder] at splitWord
    rw [Nat.mod_eq_sub_mod (by omega : 2*half ≤ x+half),
      Nat.mod_eq_of_lt (by omega : x+half-2*half < 2*half)]
    omega

theorem Word.normalized_signed_bits (x : Word) (bits k : Nat) :
    (x.normalize (2*2^bits) (2^bits)).value (2*2^bits) k =
      x.value (2*2^bits) k ^^^ (2^bits) := by
  rw [normalized_value]
  exact (bias_xor bits _ (Nat.mod_lt _ (by have h := Nat.two_pow_pos bits; omega))).symm

structure Comparison where
  signed : Bool
  reverse : Bool
  wantLess : Bool
  deriving DecidableEq

inductive Relation where
  | lt | le | gt | ge
  deriving DecidableEq

def Comparison.forOrder (signed : Bool) : Relation → Comparison
  | .lt => ⟨signed, false, true⟩
  | .le => ⟨signed, true, false⟩
  | .gt => ⟨signed, true, true⟩
  | .ge => ⟨signed, false, false⟩

def score (signed : Bool) (half : Nat) (x : Word) (k : Nat) : Int :=
  let word := x.value (2*half) k
  if signed then signedDecode half word else word

def Relation.test (rel : Relation) (x y : Int) : Bool :=
  match rel with
  | .lt => decide (x < y)
  | .le => decide (x ≤ y)
  | .gt => decide (y < x)
  | .ge => decide (y ≤ x)

def Comparison.orient (cmp : Comparison) (half : Nat) (x y : Word) : Word × Word :=
  let bias := if cmp.signed then half else 0
  let x := x.normalize (2*half) bias
  let y := y.normalize (2*half) bias
  if cmp.reverse then (y,x) else (x,y)

def Comparison.holds (cmp : Comparison) (half : Nat) (x y : Word) (k : Nat) : Bool :=
  let (x,y) := cmp.orient half x y
  decide (x.value (2*half) k < y.value (2*half) k) == cmp.wantLess

private theorem normalized_score (positive : 0 < half) (x : Word) (signed : Bool) (k : Nat) :
    (((x.normalize (2*half) (if signed then half else 0)).value (2*half) k : Nat) : Int) =
      score signed half x k + (if signed then (half : Int) else 0) := by
  rw [normalized_value]
  cases signed
  · simp [score, Word.value]
  · exact signed_bias (Nat.mod_lt _ (by omega))

theorem holds_order {half : Nat} (positive : 0 < half) (signed : Bool) (rel : Relation)
    (x y : Word) (k : Nat) :
    (Comparison.forOrder signed rel).holds half x y k =
      rel.test (score signed half x k) (score signed half y k) := by
  let m := 2*half
  let a := x.normalize m (if signed then half else 0)
  let b := y.normalize m (if signed then half else 0)
  have ax := normalized_score positive x signed k
  have by' := normalized_score positive y signed k
  change (a.value m k : Int) = _ at ax
  change (b.value m k : Int) = _ at by'
  have ab : a.value m k < b.value m k ↔ score signed half x k < score signed half y k := by omega
  have ba : b.value m k < a.value m k ↔ score signed half y k < score signed half x k := by omega
  cases rel with
  | lt =>
    change (decide (a.value m k < b.value m k) == true) = decide _
    simp [ab]
  | le =>
    change (decide (b.value m k < a.value m k) == false) = decide _
    by_cases le : score signed half x k ≤ score signed half y k
    · have nlt : ¬ b.value m k < a.value m k := fun h => by have opp := ba.mp h; omega
      simp [le, nlt]
    · have lt : b.value m k < a.value m k := ba.mpr (by omega)
      simp [le, lt]
  | gt =>
    change (decide (b.value m k < a.value m k) == true) = decide _
    simp [ba]
  | ge =>
    change (decide (a.value m k < b.value m k) == false) = decide _
    by_cases le : score signed half y k ≤ score signed half x k
    · have nlt : ¬ a.value m k < b.value m k := fun h => by have opp := ab.mp h; omega
      simp [le, nlt]
    · have lt : a.value m k < b.value m k := ab.mpr (by omega)
      simp [le, lt]

def tally (hit : Nat → Bool) : Nat → Nat
  | 0 => 0
  | n+1 => tally hit n + (hit n).toNat

theorem tally_complement (hit : Nat → Bool) (n : Nat) :
    tally (fun j => !hit j) n + tally hit n = n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [tally]
    cases hit n <;> simp <;> omega

def liftDiff (m : Nat) (x y : Word) : Word :=
  ⟨x.seed+m-y.seed, x.slope+m-y.slope⟩

theorem indicator_balance {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (k : Nat) :
    (decide (x.value m k < y.value m k)).toNat +
      (y.lift k)/m + ((liftDiff m x y).lift k)/m = (x.lift k)/m + k+1 := by
  have seedOK : y.seed ≤ x.seed+m := by omega
  have slopeOK : y.slope ≤ x.slope+m := by omega
  have diff : ((liftDiff m x y).lift k : Int) =
      (x.lift k : Int) - (y.lift k : Int) + ((k : Int)+1)*(m : Int) := by
    simp only [liftDiff, Word.lift, Int.natCast_add, Int.natCast_mul,
      Int.ofNat_sub seedOK, Int.ofNat_sub slopeOK, Int.sub_mul, Int.add_mul, Int.one_mul]
    rw [Int.mul_comm (k : Int) (m : Int)]
    omega
  have qdiff : ((liftDiff m x y).lift k : Int) / (m : Int) =
      ((x.lift k : Int) - (y.lift k : Int)) / (m : Int) + (k : Int)+1 := by
    rw [diff, Int.add_mul_ediv_right _ _ (by omega : (m : Int) ≠ 0)]
    omega
  have identity := OrderedWordFloor.indicator_eq_floors (x.lift k : Int) (y.lift k : Int)
    (m : Int) (by omega)
  rw [← Int.natCast_emod, ← Int.natCast_emod] at identity
  change (if (x.value m k : Int) < (y.value m k : Int) then 1 else 0 : Int) = _ at identity
  rw [← Int.natCast_ediv] at qdiff
  rw [← Int.natCast_ediv, ← Int.natCast_ediv] at identity
  by_cases less : x.value m k < y.value m k
  · have castLess : (x.value m k : Int) < (y.value m k : Int) := by omega
    simp only [less, castLess, decide_true, Bool.toNat_true, ite_true] at identity ⊢
    omega
  · have castLess : ¬ (x.value m k : Int) < (y.value m k : Int) := by omega
    simp only [less, castLess, decide_false, Bool.toNat_false, ite_false] at identity ⊢
    omega

theorem less_balance {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (n : Nat) :
    tally (fun k => decide (x.value m k < y.value m k)) n +
      DyadicFloorSum.spec n m y.slope y.seed + DyadicFloorSum.spec n m (liftDiff m x y).slope (liftDiff m x y).seed =
      DyadicFloorSum.spec n m x.slope x.seed + DyadicFloorSum.triangle n+n := by
  induction n with
  | zero => rfl
  | succ n ih =>
    have point := indicator_balance positive x y seed slope n
    simp only [Word.lift] at point
    simp only [tally, DyadicFloorSum.spec, DyadicFloorSum.triangle_succ]
    omega

/-- Nonnegative form of the three-floor-sums identity used by the ordered
clock. Cancellation is justified by less_balance, not by truncated
subtraction as a specification. -/
def referenceLess (m : Nat) (x y : Word) (n : Nat) : Nat :=
  let d := liftDiff m x y
  (DyadicFloorSum.spec n m x.slope x.seed + DyadicFloorSum.triangle n+n) -
    (DyadicFloorSum.spec n m y.slope y.seed + DyadicFloorSum.spec n m d.slope d.seed)

theorem referenceLess_exact {m : Nat} (positive : 0 < m) (x y : Word)
    (seed : y.seed < m) (slope : y.slope < m) (n : Nat) :
    referenceLess m x y n = tally (fun k => decide (x.value m k < y.value m k)) n := by
  have exact := less_balance positive x y seed slope n
  unfold referenceLess
  dsimp only
  omega

theorem orient_bound (cmp : Comparison) (positive : 0 < half) (x y : Word) :
    (cmp.orient half x y).2.seed < 2*half ∧ (cmp.orient half x y).2.slope < 2*half := by
  have m : 0 < 2*half := by omega
  cases reverse : cmp.reverse <;>
    simp [Comparison.orient, reverse, Word.normalize, Nat.mod_lt _ m]

def Comparison.reference (cmp : Comparison) (half : Nat) (x y : Word) (n : Nat) : Nat :=
  let (a,b) := cmp.orient half x y
  let less := referenceLess (2*half) a b n
  if cmp.wantLess then less else n-less

theorem comparison_reference_exact {half : Nat} (positive : 0 < half) (cmp : Comparison)
    (x y : Word) (n : Nat) :
    cmp.reference half x y n = tally (cmp.holds half x y) n := by
  let a := (cmp.orient half x y).1
  let b := (cmp.orient half x y).2
  let ltWord := fun k => decide (a.value (2*half) k < b.value (2*half) k)
  have bounds := orient_bound cmp positive x y
  have count := referenceLess_exact (by omega : 0 < 2*half) a b bounds.1 bounds.2 n
  change (if cmp.wantLess then referenceLess (2*half) a b n else n-referenceLess (2*half) a b n) =
    tally (fun k => ltWord k == cmp.wantLess) n
  change referenceLess (2*half) a b n = tally ltWord n at count
  rw [count]
  cases desired : cmp.wantLess with
  | false =>
    have flip : (fun k => ltWord k == false) = (fun k => !ltWord k) := by
      funext k
      cases ltWord k <;> rfl
    simp only [Bool.false_eq_true, ite_false, flip]
    have both := tally_complement ltWord n
    omega
  | true => simp

/-- Executable count: the three sums use Euclidean transposition, not
the recursive definition of the finite prefix. -/
def fastLess (m : Nat) (x y : Word) (n : Nat) : Nat :=
  let d := liftDiff m x y
  (DyadicFloorSum.euclid n m x.slope x.seed + DyadicFloorSum.triangle n+n) -
    (DyadicFloorSum.euclid n m y.slope y.seed + DyadicFloorSum.euclid n m d.slope d.seed)

theorem fastLess_eq_reference {m : Nat} (positive : 0 < m) (x y : Word) (n : Nat) :
    fastLess m x y n = referenceLess m x y n := by
  simp only [fastLess, referenceLess, DyadicFloorSum.exact _ _ _ _ positive]

def Comparison.count (cmp : Comparison) (half : Nat) (x y : Word) (n : Nat) : Nat :=
  let (a,b) := cmp.orient half x y
  let less := fastLess (2*half) a b n
  if cmp.wantLess then less else n-less

theorem Comparison.count_exact {half : Nat} (positive : 0 < half) (cmp : Comparison)
    (x y : Word) (n : Nat) : cmp.count half x y n = tally (cmp.holds half x y) n := by
  have m : 0 < 2*half := by omega
  calc
    _ = cmp.reference half x y n := by
      simp only [count, reference, fastLess_eq_reference m]
    _ = _ := comparison_reference_exact positive cmp x y n

end SodsMovingWord

/- Standalone arithmetic lemmas for the Sods quiet-prefix bounds.
   No model of the Rust interpreter or the source authorizer is assumed. -/
namespace QuietPrefix
/-- Keep one exclusive end. Below the threshold an extension is dispensable. -/
def keep (m h r : Nat) : Nat := if m < r then max h r else h

/-- Charge an uncovered suffix plus one possible boundary test per request. -/
def visits (m h : Nat) : List Nat → Nat
  | [] => 0
  | r :: rest => (r - h) + 1 + visits m (keep m h r) rest

/-- Requests can arrive in any order and can decrease as well as increase. -/
theorem visits_le (m h : Nat) (requests : List Nat) :
    visits m h requests ≤ (requests.foldr max 0 - h) + requests.length * (m + 1) := by
  induction requests generalizing h with
  | nil => simp [visits]
  | cons r rest ih =>
    have step := ih (keep m h r)
    simp only [visits, List.length_cons, Nat.succ_mul, List.foldr_cons]
    by_cases large : m < r <;> simp only [keep, large, ↓reduceIte] at step ⊢ <;> omega

/-- The same monic recurrence also applies after reduction to a smaller modulus. -/
def follows {α : Type} {m : Nat} (f : (Fin m → α) → α) (x : Nat → α) : Prop :=
  ∀ k, x (k + m) = f (fun j => x (k + j.val))

theorem equalFuture {α : Type} {m : Nat} {f : (Fin m → α) → α} {x y : Nat → α}
    (hx : follows f x) (hy : follows f y) (start : ∀ j, j < m → x j = y j) :
    ∀ n, x n = y n := by
  intro n
  induction n using Nat.strongRecOn with
  | ind n ih =>
    by_cases small : n < m
    · exact start n small
    · let k := n - m
      have e : k + m = n := Nat.sub_add_cancel (by omega)
      have block : (fun j : Fin m => x (k + j.val)) = (fun j : Fin m => y (k + j.val)) := by
        funext j
        exact ih _ (by have := j.isLt; omega)
      exact (congrArg x e.symm).trans ((hx k).trans ((congrArg f block).trans
        ((hy k).symm.trans (congrArg y e))))

/-- Interleave certified equalities without overlooking an intermediate rank. -/
theorem equalPhases {α : Type} {m p : Nat} {x y : Nat → α} (pos : 0 < p)
    (law : ∀ e, e < p → ∃ f : (Fin m → α) → α,
      follows f (fun j => x (e + p*j)) ∧ follows f (fun j => y (e + p*j)))
    (start : ∀ e j, e < p → j < m → x (e + p*j) = y (e + p*j)) (n : Nat) : x n = y n := by
  obtain ⟨f, hx, hy⟩ := law _ (Nat.mod_lt n pos)
  have eq := equalFuture hx hy (fun j hj => start _ j (Nat.mod_lt n pos) hj) (n / p)
  simpa only [Nat.mod_add_div] using eq

/-- Unsigned borrow can be detected from the modular difference and either operand. -/
theorem borrow {m l r : Nat} (hl : l < m) (hr : r < m) :
    let d := (l + m - r) % m
    (l < r ↔ l < d) ∧ (l < r ↔ m - 1 - r < d) := by
  dsimp
  by_cases h : l < r
  · rw [Nat.mod_eq_of_lt (by omega : l + m - r < m)]; omega
  · rw [Nat.mod_eq_sub_mod (by omega : m ≤ l + m - r), Nat.mod_eq_of_lt (by omega)]; omega

/-- Three budgets on a pair of integer lifts rule out both wraps and an exit. -/
theorem quietOrder (M l r dl dr e up down gap : Int)
    (strict : 0 ≤ e) (left : dl ≤ up) (right : -dr ≤ down) (loss : dr - dl ≤ gap)
    (a : up ≤ M - l) (b : down ≤ r) (c : gap ≤ l - r - e) :
    0 ≤ l + dl ∧ l + dl ≤ M ∧ 0 ≤ r + dr ∧ r + dr ≤ M ∧ r + dr + e ≤ l + dl := by
  omega

end QuietPrefix

-- Bit costs
namespace BitCost

/-- The bit cost of one arithmetic operation at the stated precision.
    Uniform per-stage constants account for the operations counted in a stage. -/
structure MulModel where
  M : Nat → Nat
  mono : ∀ {a b : Nat}, a ≤ b → M a ≤ M b
  superlin : ∀ {a b : Nat}, 0 < a → a ≤ b → b * M a ≤ a * M b

/-- Precisions paid by the lifts after the seed. The last lift is capped. -/
def liftScheduleFrom (k prec : Nat) : List Nat :=
  if h : 1 ≤ k ∧ k < prec then
    if h₂ : 2 * k < prec then
      2 * k :: liftScheduleFrom (2 * k) prec
    else [prec]
  else []
termination_by prec - k
decreasing_by omega

theorem liftSchedule_sum_add_lt (k prec : Nat) (h : 1 ≤ k ∧ k < prec) :
    (liftScheduleFrom k prec).sum + 2 * k < 3 * prec := by
  rw [liftScheduleFrom, dite_eq_left h]
  by_cases hd : 2 * k < prec
  · rw [dite_eq_left hd, List.sum_cons]
    have ih := liftSchedule_sum_add_lt (2 * k) prec ⟨by omega, hd⟩
    omega
  · rw [dite_eq_right hd, List.sum_cons, List.sum_nil]
    omega
termination_by prec - k
decreasing_by omega

theorem liftSchedule_member (b k prec : Nat) (hb : b ∈ liftScheduleFrom k prec) :
    0 < b ∧ b ≤ prec := by
  by_cases h : 1 ≤ k ∧ k < prec
  · rw [liftScheduleFrom, dite_eq_left h] at hb
    by_cases hd : 2 * k < prec
    · rw [dite_eq_left hd, List.mem_cons] at hb
      cases hb with
      | inl hb => omega
      | inr hb => exact liftSchedule_member b (2 * k) prec hb
    · rw [dite_eq_right hd, List.mem_singleton] at hb
      omega
  · rw [liftScheduleFrom, dite_eq_right h] at hb
    simp at hb
termination_by prec - k
decreasing_by omega

private theorem scaled_sum (mul : MulModel) (prec : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, 0 < b ∧ b ≤ prec) :
    prec * (xs.map mul.M).sum ≤ xs.sum * mul.M prec := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    have hb := h b (List.mem_cons_self ..)
    have hrs := ih (fun x hx => h x (List.mem_cons_of_mem b hx))
    simp only [List.map_cons, List.sum_cons, Nat.mul_add, Nat.add_mul]
    exact Nat.add_le_add (mul.superlin hb.1 hb.2) hrs

/-- The multiplication bill for all refinements, excluding the seed. -/
def liftWork (mul : MulModel) (k prec : Nat) : Nat :=
  ((liftScheduleFrom k prec).map mul.M).sum

theorem liftWork_le_three (mul : MulModel) (k prec : Nat) (hp : 0 < prec) :
    liftWork mul k prec ≤ 3 * mul.M prec := by
  have hwidth : (liftScheduleFrom k prec).sum ≤ 3 * prec := by
    by_cases h : 1 ≤ k ∧ k < prec
    · have hs := liftSchedule_sum_add_lt k prec h
      omega
    · rw [liftScheduleFrom, dite_eq_right h, List.sum_nil]
      omega
  apply Nat.le_of_mul_le_mul_left _ hp
  calc
    prec * liftWork mul k prec
        ≤ (liftScheduleFrom k prec).sum * mul.M prec :=
          scaled_sum mul prec _ (fun b hb => liftSchedule_member b k prec hb)
    _ ≤ (3 * prec) * mul.M prec := Nat.mul_le_mul_right _ hwidth
    _ = prec * (3 * mul.M prec) := by simp only [Nat.mul_assoc, Nat.mul_left_comm]

theorem stage_sum_le (cost budget : Nat → Nat) (scale : Nat) (xs : List Nat)
    (h : ∀ b ∈ xs, cost b ≤ scale * budget b) :
    (xs.map cost).sum ≤ scale * (xs.map budget).sum := by
  induction xs with
  | nil => simp
  | cons b xs ih =>
    simp only [List.map_cons, List.sum_cons, Nat.mul_add]
    exact Nat.add_le_add (h b (List.mem_cons_self ..))
      (ih (fun t ht => h t (List.mem_cons_of_mem b ht)))

/-- If each stage is billed by the same multiplier of its own precision cost,
    the total stage bill is at most three final-precision bills. -/
theorem lift_charge_le (mul : MulModel) (cost : Nat → Nat) (scale k prec : Nat)
    (hp : 0 < prec) (h : ∀ b ∈ liftScheduleFrom k prec, cost b ≤ scale * mul.M b) :
    ((liftScheduleFrom k prec).map cost).sum ≤ scale * (3 * mul.M prec) := by
  exact Nat.le_trans (stage_sum_le cost mul.M scale _ h)
    (Nat.mul_le_mul_left scale (liftWork_le_three mul k prec hp))

/-- The rank encoding length used to make logarithmic surfaces explicit. -/
def rankWidth (N : Nat) : Nat := (N + 2).log2 + 1

theorem rankWidth_bounds (N : Nat) :
    2 ^ (rankWidth N - 1) ≤ N + 2 ∧ N + 2 < 2 ^ rankWidth N := by
  have h := @Nat.le_log2 (N + 2) ((N + 2).log2) (by omega)
  constructor
  · simpa [rankWidth] using h.mp (Nat.le_refl _)
  · by_cases ht : 2 ^ rankWidth N ≤ N + 2
    · have ht' := (@Nat.le_log2 (N + 2) (rankWidth N) (by omega)).mpr ht
      simp [rankWidth] at ht'
      omega
    · omega

/-- If a rank must fit in a fixed bounded encoding, the admissible horizon is
    bounded too. This does not constrain an external unbounded horizon. -/
theorem bounded_rank_of_fixed_capacity {N capacity : Nat} (h : rankWidth N ≤ capacity) :
    N + 2 < 2 ^ capacity := by
  exact Nat.lt_of_lt_of_le (rankWidth_bounds N).2
    (Nat.pow_le_pow_right (by decide) h)

private theorem log2_add_one_le (n : Nat) (hn : 0 < n) : n.log2 + 1 ≤ n := by
  by_cases h : n ≤ n.log2
  · have hp := (@Nat.le_log2 n n (by omega)).mp h
    have ht : n < 2 ^ n := Nat.lt_two_pow_self
    omega
  · omega

private theorem fourth_step (n : Nat) (hn : 6 ≤ n) :
    (n + 1) ^ 4 ≤ n ^ 4 * 2 := by
  have hratio : 6 * (n + 1) ≤ 7 * n := by omega
  have hpow := Nat.pow_le_pow_left hratio 4
  rw [Nat.mul_pow, Nat.mul_pow] at hpow
  apply Nat.le_of_mul_le_mul_left _ (show 0 < 6 ^ 4 by decide)
  calc
    6 ^ 4 * (n + 1) ^ 4 ≤ 7 ^ 4 * n ^ 4 := hpow
    _ ≤ (6 ^ 4 * 2) * n ^ 4 :=
      Nat.mul_le_mul_right _ (show 7 ^ 4 ≤ 6 ^ 4 * 2 by decide)
    _ = 6 ^ 4 * (n ^ 4 * 2) := by simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]

private theorem fourth_le_pow_two (n : Nat) (hn : 16 ≤ n) : n ^ 4 ≤ 2 ^ n := by
  induction n with
  | zero => omega
  | succ n ih =>
    by_cases h : 16 ≤ n
    · rw [Nat.pow_succ]
      exact Nat.le_trans (fourth_step n (by omega)) (Nat.mul_le_mul_right 2 (ih h))
    · have he : n = 15 := by omega
      subst n
      decide

/-- An explicit polylogarithmic majorant is eventually smaller than N even
    after multiplying it by any fixed natural scale A. -/
theorem polylog_little_o_linear (A : Nat) :
    ∃ N₀, ∀ N, N₀ ≤ N → A * ((N + 2).log2 + 1) ^ 3 < N := by
  let t := max 16 (8 * A + 3)
  refine ⟨2 ^ t, ?_⟩
  intro N hN
  let n := (N + 2).log2
  have htn : t ≤ n := (@Nat.le_log2 (N + 2) t (by omega)).mpr (by omega)
  have h16 : 16 ≤ n := Nat.le_trans (Nat.le_max_left _ _) htn
  have hA : 8 * A + 3 ≤ n := Nat.le_trans (Nat.le_max_right _ _) htn
  have hcube : (n + 1) ^ 3 ≤ 8 * n ^ 3 := by
    have h := Nat.pow_le_pow_left (show n + 1 ≤ 2 * n by omega) 3
    simpa only [Nat.mul_pow] using h
  have hnp : 1 ≤ n ^ 3 := Nat.pow_pos (by omega)
  have h₃ : 3 ≤ 3 * n ^ 3 := by
    simpa only [Nat.mul_one] using Nat.mul_le_mul_left 3 hnp
  have hlimit : A * (n + 1) ^ 3 + 3 ≤ n ^ 4 := by
    calc
      A * (n + 1) ^ 3 + 3 ≤ A * (8 * n ^ 3) + 3 * n ^ 3 :=
        Nat.add_le_add (Nat.mul_le_mul_left A hcube) h₃
      _ = (8 * A + 3) * n ^ 3 := by
        rw [Nat.add_mul, Nat.mul_comm 8 A, Nat.mul_assoc A 8]
      _ ≤ n * n ^ 3 := Nat.mul_le_mul_right _ hA
      _ = n ^ 4 := by rw [show n ^ 4 = n ^ 3 * n from Nat.pow_succ n 3, Nat.mul_comm]
  have hpow := fourth_le_pow_two n h16
  have hfloor : 2 ^ n ≤ N + 2 :=
    (@Nat.le_log2 (N + 2) n (by omega)).mp (Nat.le_refl _)
  change A * (n + 1) ^ 3 < N
  omega

/-- Genuine little-o: every fixed multiple of the modeled cost is eventually
    below the linear reference, not just one fixed comparison. -/
theorem every_scale_eventually (A : Nat) (cost : Nat → Nat)
    (h : ∀ N, cost N ≤ A * rankWidth N ^ 3) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * cost N < N := by
  intro K
  cases polylog_little_o_linear (K * A) with
  | intro N₀ hN₀ =>
    refine ⟨N₀, ?_⟩
    intro N hN
    exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_left K (h N))
      (by simpa only [rankWidth, Nat.mul_assoc] using hN₀ N hN)

/-- Six nonnegative charges. External observations are not included. -/
structure StageCosts where
  admission : Nat
  nonzero : Nat
  coefficients : Nat
  factor : Nat
  roots : Nat
  state : Nat

def StageCosts.total (cost : StageCosts) : Nat :=
  cost.admission + cost.nonzero + cost.coefficients + cost.factor + cost.roots + cost.state

/-- Interface between the algorithms' operation counts and this bit model.
    Each weight is independent of the varying horizon and arithmetic width.
    This structure is not an accounting theorem about particular machine code. -/
structure StageBounds (mul : MulModel) (weight : StageCosts)
    (N w d q seed prec : Nat) (cost : StageCosts) : Prop where
  admission : cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w)
  nonzero : cost.nonzero ≤ weight.nonzero * mul.M w
  coefficients : cost.coefficients ≤ weight.coefficients * (w * mul.M w)
  factor : cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec)
  roots : cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec)
  state : cost.state ≤ weight.state * (rankWidth N * mul.M w)

/-- One precision dominating the data, shadow arithmetic, and rank widths. -/
def workWidth (N w prec : Nat) : Nat := max w (max prec (rankWidth N))

/-- Constants left once all terms are charged against the same width. -/
def workConstant (weight : StageCosts) (q : Nat) : Nat :=
  2 * weight.admission + weight.nonzero + weight.coefficients +
    weight.factor * (3 * (q + 1)) + weight.roots * (q + 1) ^ 3 + weight.state

theorem total_le_width (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec : Nat) (hd : d + 1 ≤ w) (hp : 0 < prec)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤ workConstant weight q * (workWidth N w prec * mul.M (workWidth N w prec)) := by
  let W := workWidth N w prec
  let B := W * mul.M W
  have hw : w ≤ W := Nat.le_max_left _ _
  have hpW : prec ≤ W := Nat.le_trans (Nat.le_max_left _ _) (Nat.le_max_right w _)
  have hr : rankWidth N ≤ W := Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  have hP : 0 < W := by omega
  have hMw : mul.M w ≤ mul.M W := mul.mono hw
  have hMp : mul.M prec ≤ mul.M W := mul.mono hpW
  have hLog := log2_add_one_le (w + 1) (by omega)
  have hAdmission : cost.admission ≤ (2 * weight.admission) * B := by
    calc
      cost.admission ≤ weight.admission * (((w + 1).log2 + 1) * mul.M w) :=
        bounds.admission
      _ ≤ weight.admission * ((2 * W) * mul.M W) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul (by omega) hMw)
      _ = (2 * weight.admission) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hNonzero : cost.nonzero ≤ weight.nonzero * B :=
    Nat.le_trans bounds.nonzero
      (Nat.mul_le_mul_left _ (Nat.le_trans hMw (Nat.le_mul_of_pos_left _ hP)))
  have hCoefficients : cost.coefficients ≤ weight.coefficients * B :=
    Nat.le_trans bounds.coefficients (Nat.mul_le_mul_left _ (Nat.mul_le_mul hw hMw))
  have hFactor : cost.factor ≤ (weight.factor * (3 * (q + 1))) * B := by
    have hLift := Nat.le_trans (liftWork_le_three mul seed prec hp)
      (Nat.mul_le_mul_left 3 hMp)
    calc
      cost.factor ≤ weight.factor * ((d + 1) * (q + 1) * liftWork mul seed prec) :=
        bounds.factor
      _ ≤ weight.factor * (W * (q + 1) * (3 * mul.M W)) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul
          (Nat.mul_le_mul_right _ (Nat.le_trans hd hw)) hLift)
      _ = (weight.factor * (3 * (q + 1))) * B := by
        simp only [B, Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
  have hRoots : cost.roots ≤ (weight.roots * (q + 1) ^ 3) * B := by
    calc
      cost.roots ≤ weight.roots * ((q + 1) ^ 3 * mul.M prec) := bounds.roots
      _ ≤ weight.roots * ((q + 1) ^ 3 * B) :=
        Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _
          (Nat.le_trans hMp (Nat.le_mul_of_pos_left _ hP)))
      _ = (weight.roots * (q + 1) ^ 3) * B := (Nat.mul_assoc _ _ _).symm
  have hState : cost.state ≤ weight.state * B :=
    Nat.le_trans bounds.state (Nat.mul_le_mul_left _ (Nat.mul_le_mul hr hMw))
  change cost.total ≤ workConstant weight q * B
  simp only [StageCosts.total, workConstant, Nat.add_mul]
  omega

theorem workWidth_bounds (N w prec widthScale : Nat)
    (hw : w ≤ widthScale * rankWidth N) (hp : prec ≤ 2 * w) :
    rankWidth N ≤ workWidth N w prec ∧
      workWidth N w prec ≤ (2 * widthScale + 1) * rankWidth N := by
  constructor
  · exact Nat.le_trans (Nat.le_max_right _ _) (Nat.le_max_right w _)
  · have hwidth : widthScale * rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.mul_le_mul_right _ (by omega)
    have hshadow : 2 * w ≤ (2 * widthScale + 1) * rankWidth N := by
      calc
        2 * w ≤ 2 * (widthScale * rankWidth N) := Nat.mul_le_mul_left 2 hw
        _ = (2 * widthScale) * rankWidth N := (Nat.mul_assoc ..).symm
        _ ≤ _ := Nat.mul_le_mul_right _ (by omega)
    have hRank : rankWidth N ≤ (2 * widthScale + 1) * rankWidth N :=
      Nat.le_mul_of_pos_left _ (by omega)
    exact Nat.max_le.mpr ⟨Nat.le_trans hw hwidth,
      Nat.max_le.mpr ⟨Nat.le_trans hp hshadow, hRank⟩⟩

/-- A concrete regular cost model for schoolbook multiplication. -/
def schoolbook : MulModel where
  M n := n ^ 2
  mono := fun h => Nat.pow_le_pow_left h 2
  superlin := by
    intro a b _hab h
    rw [show a ^ 2 = a * a by simp [Nat.pow_succ],
      show b ^ 2 = b * b by simp [Nat.pow_succ]]
    calc
      b * (a * a) = (a * b) * a := by
        rw [Nat.mul_comm a b, Nat.mul_assoc]
      _ ≤ (a * b) * b := Nat.mul_le_mul_left _ h
      _ = a * (b * b) := Nat.mul_assoc ..

theorem total_le_polylog_cube (mul : MulModel) (weight cost : StageCosts)
    (N w d q seed prec widthScale mulScale : Nat)
    (hd : d + 1 ≤ w) (hp : 0 < prec) (hw : w ≤ widthScale * rankWidth N)
    (hshadow : prec ≤ 2 * w) (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : StageBounds mul weight N w d q seed prec cost) :
    cost.total ≤
      (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3) * rankWidth N ^ 3 := by
  let W := workWidth N w prec
  let C := workConstant weight q
  let S := 2 * widthScale + 1
  have hW : W ≤ S * rankWidth N := (workWidth_bounds N w prec widthScale hw hshadow).2
  calc
    cost.total ≤ C * (W * mul.M W) := total_le_width mul weight cost N w d q seed prec hd hp bounds
    _ ≤ C * (W * (mulScale * W ^ 2)) := Nat.mul_le_mul_left _ (Nat.mul_le_mul_left _ (hM W))
    _ = (C * mulScale) * W ^ 3 := by
      rw [show W ^ 3 = W ^ 2 * W from Nat.pow_succ W 2]
      simp only [Nat.mul_assoc, Nat.mul_left_comm, Nat.mul_comm]
    _ ≤ (C * mulScale) * (S * rankWidth N) ^ 3 :=
      Nat.mul_le_mul_left _ (Nat.pow_le_pow_left hW 3)
    _ = (C * mulScale * S ^ 3) * rankWidth N ^ 3 := by
      simp only [Nat.mul_pow, Nat.mul_assoc]

/-- Overall little-o with the modeled six charges and bounded degree after
    factor extraction. The width scales with the rank and the constants do not.
    Mandatory I/O or observation charges require their own separate bound. -/
theorem total_little_o_linear (mul : MulModel) (weight : StageCosts)
    (w d seed prec : Nat → Nat) (cost : Nat → StageCosts) (q widthScale mulScale : Nat)
    (hd : ∀ N, d N + 1 ≤ w N) (hp : ∀ N, 0 < prec N)
    (hw : ∀ N, w N ≤ widthScale * rankWidth N) (hshadow : ∀ N, prec N ≤ 2 * w N)
    (hM : ∀ n, mul.M n ≤ mulScale * n ^ 2)
    (bounds : ∀ N, StageBounds mul weight N (w N) (d N) q (seed N) (prec N) (cost N)) :
    ∀ K : Nat, ∃ N₀, ∀ N, N₀ ≤ N → K * (cost N).total < N := by
  apply every_scale_eventually
    (workConstant weight q * mulScale * (2 * widthScale + 1) ^ 3)
  intro N
  exact total_le_polylog_cube mul weight (cost N) N (w N) (d N) q (seed N) (prec N)
    widthScale mulScale (hd N) (hp N) (hw N) (hshadow N) hM (bounds N)

end BitCost
