import Std

namespace Sods.OrderedRecords

section Stable

variable {A B E : Type}

abbrev Bytes (A B : Type) := A → B
abbrev Patch (A B : Type) := A → Option B

def publish (old : Bytes A B) (patch : Patch A B) : Bytes A B :=
  fun site => (patch site).getD (old site)

def Agree (footprint : A → Prop) (x y : Bytes A B) : Prop :=
  ∀ site, footprint site → x site = y site

/-- Every address in the read footprint lacks write authority. Only the
nonempty bytes of a successful patch need actual write authority. -/
theorem publish_preserves (footprint : A → Prop) (writable : A → Prop)
    (noWrite : ∀ site, footprint site → ¬ writable site)
    (old : Bytes A B) (patch : Patch A B)
    (permitted : ∀ site b, patch site = some b → writable site) :
    Agree footprint old (publish old patch) := by
  intro site covered
  cases h : patch site with
  | none => simp [publish, h]
  | some b => exact (noWrite site covered (permitted site b h)).elim

/-- Access classification is supplied by the same immutable owner; the
first failed byte can occur even in a successfully sealed footprint. -/
def read (rights : A → Option E) (bytes : Bytes A B) : List A → Except E (List B)
  | [] => .ok []
  | site :: rest =>
    match rights site with
    | some e => .error e
    | none =>
      match read rights bytes rest with
      | .error e => .error e
      | .ok values => .ok (bytes site :: values)

theorem read_congr (rights : A → Option E) (footprint : A → Prop) {x y : Bytes A B}
    (same : Agree footprint x y) (sites : List A)
    (covered : ∀ site ∈ sites, footprint site) :
    read rights x sites = read rights y sites := by
  induction sites with
  | nil => rfl
  | cons site rest ih =>
    have head : footprint site := covered site (by simp)
    have tail : ∀ a ∈ rest, footprint a := fun a ha => covered a (by simp [ha])
    simp only [read]
    rw [ih tail, same site head]

def publishAll (initial : Bytes A B) (writes : List (Patch A B)) : Bytes A B :=
  writes.foldl publish initial

theorem publishAll_preserves (footprint : A → Prop) (writable : A → Prop)
    (noWrite : ∀ site, footprint site → ¬ writable site)
    (initial : Bytes A B) (writes : List (Patch A B))
    (permitted : ∀ p ∈ writes, ∀ site b, p site = some b → writable site) :
    Agree footprint initial (publishAll initial writes) := by
  induction writes generalizing initial with
  | nil => intro site _; rfl
  | cons p ps ih =>
    intro site covered
    have h : Agree footprint initial (publish initial p) :=
      publish_preserves footprint writable noWrite initial p fun a b hp =>
        permitted p (by simp) a b hp
    have tail : ∀ q ∈ ps, ∀ a b, q a = some b → writable a :=
      fun q hq a b hab => permitted q (by simp [hq]) a b hab
    exact (h site covered).trans (ih (publish initial p) tail site covered)

/-- The equality is for the complete observable response, not merely
successful loads. Delaying any before of permitted stores preserves
both data and the first denied-byte outcome on each funded read. -/
theorem ordered_read_stable (rights : A → Option E) (footprint writable : A → Prop)
    (noWrite : ∀ site, footprint site → ¬ writable site)
    (initial : Bytes A B) (writes : List (Patch A B))
    (permitted : ∀ p ∈ writes, ∀ site b, p site = some b → writable site)
    (sites : List A) (covered : ∀ site ∈ sites, footprint site) :
    read rights initial sites = read rights (publishAll initial writes) sites :=
  read_congr rights footprint (publishAll_preserves footprint writable noWrite initial writes permitted)
    sites covered


/-- An immutable file view supplies the same bytes as a funded owner read
after any permitted publications, provided that the whole funded read is
inside the admitted file view. No equality is assumed outside that span. -/
theorem funded_file_view (rights : A → Option E) (footprint writable : A → Prop)
    (readable : ∀ site, footprint site → rights site = none)
    (noWrite : ∀ site, footprint site → ¬ writable site)
    (initial file : Bytes A B) (fileAgrees : Agree footprint initial file)
    (writes : List (Patch A B))
    (permitted : ∀ p ∈ writes, ∀ site b, p site = some b → writable site)
    (sites : List A) (covered : ∀ site ∈ sites, footprint site) :
    read rights (publishAll initial writes) sites = .ok (sites.map file) := by
  rw [← ordered_read_stable rights footprint writable noWrite initial writes permitted sites covered,
    read_congr rights footprint fileAgrees sites covered]
  induction sites with
  | nil => rfl
  | cons site rest ih =>
    have head : footprint site := covered site (by simp)
    have tail : ∀ a ∈ rest, footprint a := fun a ha => covered a (by simp [ha])
    simp [read, readable site head, ih tail]

end Stable

section Sticky

variable {Q A V : Type}

def rank (next : Q → Q) : Nat → Q → Q
  | 0, q => q
  | n+1, q => rank next n (next q)

/-- This expression selectively overwrites one lane. Its value may depend
on the common state before the record and on the arm observation, but
cannot consume the lane’s previous contents. -/
def step (next : Q → Q) (overwrite : Q → A → Option V) (s : Q × V) (arm : A) : Q × V :=
  (next s.1, (overwrite s.1 arm).getD s.2)

def newest (next : Q → Q) (overwrite : Q → A → Option V) (q : Q) : List A → Option V
  | [] => none
  | arm :: rest => (newest next overwrite (next q) rest).or (overwrite q arm)

theorem restore_latest (next : Q → Q) (overwrite : Q → A → Option V) (q : Q) (lane : V)
    (arms : List A) :
    arms.foldl (step next overwrite) (q,lane) =
      (rank next arms.length q, (newest next overwrite q arms).getD lane) := by
  induction arms generalizing q lane with
  | nil => rfl
  | cons arm rest ih =>
    simp only [List.foldl_cons, step, List.length_cons, rank, newest]
    rw [ih]
    cases newest next overwrite (next q) rest <;> rfl

theorem newest_append_known (next : Q → Q) (overwrite : Q → A → Option V)
    (q : Q) (before : List A) (a : A) :
    newest next overwrite q (before ++ [a]) =
      (overwrite (rank next before.length q) a).or (newest next overwrite q before) := by
  induction before generalizing q with
  | nil => simp [newest, rank]
  | cons b rest ih =>
    simp only [List.cons_append, newest, List.length_cons, rank]
    rw [ih]
    cases overwrite (rank next rest.length (next q)) a <;> rfl

/-- If a later arm actually writes, older observations do not enter its
value, irrespective of the previous lane or the preceding arm sequence. -/
theorem latest_overrides_history (next : Q → Q) (overwrite : Q → A → Option V)
    (q : Q) (initial value : V) (before : List A) (a : A)
    (last : overwrite (rank next before.length q) a = some value) :
    ((before ++ [a]).foldl (step next overwrite) (q, initial)).2 = value := by
  rw [restore_latest, newest_append_known, last]
  rfl

end Sticky

section LatestByArm

variable {A V : Type}

def Chronological (xs : List (Nat × A)) : Prop :=
  xs.Pairwise fun a b => a.1 < b.1

def later (a b : Option (Nat × A)) : Option (Nat × A) :=
  match a, b with
  | none, x | x, none => x
  | some x, some y => if x.1 ≥ y.1 then some x else some y

def lastWhere (p : A → Bool) : List (Nat × A) → Option (Nat × A)
  | [] => none
  | x :: xs => (lastWhere p xs).or (if p x.2 then some x else none)

theorem lastWhere_mem (p : A → Bool) (xs : List (Nat × A)) (x : Nat × A)
    (h : lastWhere p xs = some x) : x ∈ xs := by
  induction xs with
  | nil => simp [lastWhere] at h
  | cons y ys ih =>
    cases g : lastWhere p ys with
    | none =>
      by_cases hit : p y.2 = true
      · have eq : y = x := by simpa [lastWhere, g, hit] using h
        exact eq ▸ List.mem_cons_self
      · simp [lastWhere, g, hit] at h
    | some z =>
      have eq : z = x := by simpa [lastWhere, g] using h
      exact List.mem_cons_of_mem y (ih (eq ▸ g))

private theorem lastWhere_union (p q : A → Bool) (xs : List (Nat × A))
    (order : Chronological xs) :
    lastWhere (fun a => p a || q a) xs = later (lastWhere p xs) (lastWhere q xs) := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    have pair := List.pairwise_cons.mp order
    have combined := ih pair.2
    simp only [lastWhere]
    rw [combined]
    cases lp : lastWhere p xs with
    | none =>
      cases rq : lastWhere q xs with
      | none => by_cases hp : p x.2 = true <;> by_cases hq : q x.2 = true <;> simp [hp, hq, later, Option.or]
      | some z =>
        have older : x.1 < z.1 := pair.1 z (lastWhere_mem q xs z rq)
        by_cases hp : p x.2 = true <;> simp [hp, later, Option.or, Nat.not_le_of_gt older]
    | some y =>
      cases rq : lastWhere q xs with
      | none =>
        have older : x.1 ≤ y.1 := Nat.le_of_lt (pair.1 y (lastWhere_mem p xs y lp))
        by_cases hq : q x.2 = true <;> simp [hq, later, Option.or, older]
      | some z => by_cases hz : z.1 ≤ y.1 <;> simp [later, hz, Option.or]

/-- Select one latest occurrence per arm, then choose the higher rank.
The lane's overwrite set must be determined by the arm; the actual
overwrite value can still use ranked quiet state and replies. -/
theorem latest_by_arm (tag : A → Bool) (low high : Bool) (xs : List (Nat × A))
    (order : Chronological xs) :
    lastWhere (fun a => if tag a then high else low) xs =
      later (lastWhere (fun a => !tag a && low) xs)
        (lastWhere (fun a => tag a && high) xs) := by
  have eq : (fun a => if tag a then high else low) =
      (fun a => (!tag a && low) || (tag a && high)) := by
    funext a
    cases tag a <;> simp
  rw [eq]
  exact lastWhere_union _ _ xs order

end LatestByArm

#print axioms Sods.OrderedRecords.latest_by_arm
#print axioms Sods.OrderedRecords.ordered_read_stable
#print axioms Sods.OrderedRecords.funded_file_view
#print axioms Sods.OrderedRecords.restore_latest
#print axioms Sods.OrderedRecords.latest_overrides_history

end Sods.OrderedRecords
