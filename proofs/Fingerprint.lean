import Std

set_option autoImplicit false

namespace Viinovi.Fingerprint

abbrev Byte := BitVec 8
abbrev Bytes := List Byte
abbrev Hash := Bytes → Bytes

def be64 (n : BitVec 64) : Bytes :=
  [n.extractLsb' 56 8, n.extractLsb' 48 8, n.extractLsb' 40 8,
   n.extractLsb' 32 8, n.extractLsb' 24 8, n.extractLsb' 16 8,
   n.extractLsb' 8 8, n.extractLsb' 0 8]

@[simp] theorem be64_length (n : BitVec 64) : (be64 n).length = 8 := rfl

private theorem extract_byte_bit_eq {n start i : Nat} {x y : BitVec n}
    (h : x.extractLsb' start 8 = y.extractLsb' start 8)
    (lo : start ≤ i) (hi : i < start + 8) : x.getLsbD i = y.getLsbD i := by
  have eq := congrArg (fun byte : Byte => byte.getLsbD (i - start)) h
  have within : i - start < 8 := by omega
  have offset : start + (i - start) = i := by omega
  simpa [BitVec.getLsbD_extractLsb', within, offset] using eq

theorem be64_injective {x y : BitVec 64} (h : be64 x = be64 y) : x = y := by
  simp [be64] at h
  rcases h with ⟨h56, h48, h40, h32, h24, h16, h8, h0⟩
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  by_cases c0 : i < 8
  · exact extract_byte_bit_eq h0 (by omega) (by omega)
  by_cases c8 : i < 16
  · exact extract_byte_bit_eq h8 (by omega) (by omega)
  by_cases c16 : i < 24
  · exact extract_byte_bit_eq h16 (by omega) (by omega)
  by_cases c24 : i < 32
  · exact extract_byte_bit_eq h24 (by omega) (by omega)
  by_cases c32 : i < 40
  · exact extract_byte_bit_eq h32 (by omega) (by omega)
  by_cases c40 : i < 48
  · exact extract_byte_bit_eq h40 (by omega) (by omega)
  by_cases c48 : i < 56
  · exact extract_byte_bit_eq h48 (by omega) (by omega)
  exact extract_byte_bit_eq h56 (by omega) (by omega)

def be32 (n : BitVec 32) : Bytes :=
  [n.extractLsb' 24 8, n.extractLsb' 16 8, n.extractLsb' 8 8, n.extractLsb' 0 8]

@[simp] theorem be32_length (n : BitVec 32) : (be32 n).length = 4 := rfl

theorem be32_injective {x y : BitVec 32} (h : be32 x = be32 y) : x = y := by
  simp [be32] at h
  rcases h with ⟨h24, h16, h8, h0⟩
  apply BitVec.eq_of_getLsbD_eq
  intro i hi
  by_cases c0 : i < 8
  · exact extract_byte_bit_eq h0 (by omega) (by omega)
  by_cases c8 : i < 16
  · exact extract_byte_bit_eq h8 (by omega) (by omega)
  by_cases c16 : i < 24
  · exact extract_byte_bit_eq h16 (by omega) (by omega)
  exact extract_byte_bit_eq h24 (by omega) (by omega)

/-- The Rust encoding: eight big-endian bytes followed by the field payload. -/
def field (x : Bytes) : Bytes := be64 (BitVec.ofNat 64 x.length) ++ x

def encodeFields : List Bytes → Bytes
  | [] => []
  | x :: xs => field x ++ encodeFields xs

def ValidFields (xs : List Bytes) : Prop := ∀ x ∈ xs, x.length < 2^64

@[simp] theorem field_length (x : Bytes) : (field x).length = 8 + x.length := by
  simp [field]

/-- The wire encoding is injective on representable field lists. -/
theorem encodeFields_injective (xs ys : List Bytes)
    (hx : ValidFields xs) (hy : ValidFields ys)
    (h : encodeFields xs = encodeFields ys) : xs = ys := by
  induction xs generalizing ys with
  | nil =>
      cases ys with
      | nil => rfl
      | cons y ys =>
          have hl := congrArg List.length h
          simp [encodeFields] at hl <;> omega
  | cons x xs ih =>
      cases ys with
      | nil =>
          have hl := congrArg List.length h
          simp [encodeFields] at hl <;> omega
      | cons y ys =>
          have hh : be64 (BitVec.ofNat 64 x.length) = be64 (BitVec.ofNat 64 y.length) := by
            have ht := congrArg (List.take 8) h
            simpa [encodeFields, field, be64, List.append_assoc] using ht
          have hlen := congrArg BitVec.toNat (be64_injective hh)
          have hxl := hx x (by simp)
          have hyl := hy y (by simp)
          simp [BitVec.toNat_ofNat, Nat.mod_eq_of_lt hxl, Nat.mod_eq_of_lt hyl] at hlen
          have htail : x ++ encodeFields xs = y ++ encodeFields ys := by
            have hd := congrArg (List.drop 8) h
            simpa [encodeFields, field, be64, List.append_assoc] using hd
          have heq : x = y := by
            have ht := congrArg (List.take x.length) htail
            rw [List.take_append_of_le_length (Nat.le_refl _), List.take_length] at ht
            rw [hlen, List.take_append_of_le_length (Nat.le_refl _), List.take_length] at ht
            exact ht
          subst y
          have hrest := congrArg (List.drop x.length) htail
          simp at hrest
          exact congrArg (List.cons x) (ih ys (fun z hz => hx z (by simp [hz])) (fun z hz => hy z (by simp [hz])) hrest)

/-- The ASCII tag bytes and literal NUL used by the version-two encoding. -/
def bytes (s : String) : Bytes := s.toUTF8.data.toList.map UInt8.toBitVec

def domainPrefix : Bytes := bytes "viinovi-structural-v2" ++ [0]

def frame (tag : Bytes) (fields : List Bytes) : Bytes := domainPrefix ++ encodeFields (tag :: fields)

def framedHash (H : Hash) (tag : Bytes) (fields : List Bytes) : Bytes := H (frame tag fields)

theorem frame_injective {tag tag' : Bytes} {xs ys : List Bytes}
    (hx : ValidFields (tag :: xs)) (hy : ValidFields (tag' :: ys))
    (h : frame tag xs = frame tag' ys) : tag = tag' ∧ xs = ys := by
  exact List.cons.inj (encodeFields_injective _ _ hx hy (List.append_cancel_left h))

/-- A local collision assumption, restricted to the actual hash inputs. -/
def CollisionFreeOn (H : Hash) (inputs : List Bytes) : Prop :=
  ∀ ⦃x y⦄, x ∈ inputs → y ∈ inputs → H x = H y → x = y

theorem CollisionFreeOn.restrict {H : Hash} {xs ys : List Bytes}
    (h : CollisionFreeOn H xs) (sub : ys ⊆ xs) : CollisionFreeOn H ys := by
  intro a b ha hb heq
  exact h (sub ha) (sub hb) heq

theorem frame_binding {H : Hash} {inputs : List Bytes} {tag tag' : Bytes}
    {xs ys : List Bytes} (collision : CollisionFreeOn H inputs)
    (hx : ValidFields (tag :: xs)) (hy : ValidFields (tag' :: ys))
    (hmx : frame tag xs ∈ inputs) (hmy : frame tag' ys ∈ inputs)
    (heq : framedHash H tag xs = framedHash H tag' ys) : tag = tag' ∧ xs = ys :=
  frame_injective hx hy (collision hmx hmy heq)

/-- A real fixed-width hash satisfies this simple representability assumption. -/
def BoundedHash (H : Hash) : Prop := ∀ input, (H input).length < 2^64

private theorem valid_two_fields {tag a b : Bytes}
    (ht : tag.length < 2^64) (ha : a.length < 2^64) (hb : b.length < 2^64) :
    ValidFields [tag, a, b] := by
  intro x hx
  simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
  rcases hx with rfl | rfl | rfl <;> assumption

private theorem valid_one_field {tag a : Bytes} (ht : tag.length < 2^64) (ha : a.length < 2^64) :
    ValidFields [tag, a] := by
  intro x hx
  simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
  rcases hx with rfl | rfl <;> assumption

/-- Recursive reference representation of the compressed Merkle trie.
    Keys and values are the already-hashed, fixed-width routing and entry bytes. -/
inductive Trie where
  | empty
  | bucket (key : Bytes) (entries : List Bytes)
  | branch (split : BitVec 32) (left right : Trie)
  deriving DecidableEq, Repr

namespace Trie

def tag : Trie → Bytes
  | empty => bytes "trie-empty"
  | bucket _ _ => bytes "trie-leaf"
  | branch _ _ _ => bytes "trie-branch"

def digest (H : Hash) : Trie → Bytes
  | empty => framedHash H (bytes "trie-empty") []
  | bucket key entries => framedHash H (bytes "trie-leaf") (key :: entries)
  | branch split left right => framedHash H (bytes "trie-branch")
      [be32 split, digest H left, digest H right]

def fields (H : Hash) : Trie → List Bytes
  | empty => []
  | bucket key entries => key :: entries
  | branch split left right => [be32 split, digest H left, digest H right]

def message (H : Hash) (t : Trie) : Bytes := frame t.tag (t.fields H)

theorem digest_message (H : Hash) (t : Trie) : t.digest H = H (t.message H) := by
  cases t <;> rfl

def transcript (H : Hash) : Trie → List Bytes
  | empty => [message H empty]
  | bucket key entries => [message H (bucket key entries)]
  | branch split left right => message H (branch split left right) ::
      (transcript H left ++ transcript H right)

def Valid (H : Hash) : Trie → Prop
  | empty => ValidFields ((tag empty) :: fields H empty)
  | bucket key entries => ValidFields ((tag (bucket key entries)) :: fields H (bucket key entries))
  | branch split left right => ValidFields ((tag (branch split left right)) :: fields H (branch split left right)) ∧ Valid H left ∧ Valid H right

theorem valid_root {H : Hash} {t : Trie} (h : t.Valid H) : ValidFields (t.tag :: t.fields H) := by
  cases t <;> simp only [Valid] at h
  · exact h
  · exact h
  · exact h.1

theorem message_mem_transcript (H : Hash) (t : Trie) : t.message H ∈ t.transcript H := by
  cases t <;> simp [transcript]

private theorem empty_ne_bucket : bytes "trie-empty" ≠ bytes "trie-leaf" := by decide
private theorem empty_ne_branch : bytes "trie-empty" ≠ bytes "trie-branch" := by decide
private theorem bucket_ne_branch : bytes "trie-leaf" ≠ bytes "trie-branch" := by decide

/-- The local collision hypothesis can be restricted to the two left subtrees. -/
private theorem branch_left_subset (H : Hash) (s t : BitVec 32) (l r l' r' : Trie) :
    l.transcript H ++ l'.transcript H ⊆
    (branch s l r).transcript H ++ (branch t l' r').transcript H := by
  intro x hx
  simp only [transcript, List.mem_append, List.mem_cons] at hx ⊢
  rcases hx with h | h
  · exact Or.inl (Or.inr (Or.inl h))
  · exact Or.inr (Or.inr (Or.inl h))

private theorem branch_right_subset (H : Hash) (s t : BitVec 32) (l r l' r' : Trie) :
    r.transcript H ++ r'.transcript H ⊆
    (branch s l r).transcript H ++ (branch t l' r').transcript H := by
  intro x hx
  simp only [transcript, List.mem_append, List.mem_cons] at hx ⊢
  rcases hx with h | h
  · exact Or.inl (Or.inr (Or.inr h))
  · exact Or.inr (Or.inr (Or.inr h))

private theorem root_binding {H : Hash} {x y : Trie}
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (x.transcript H ++ y.transcript H))
    (heq : x.digest H = y.digest H) : x.tag = y.tag ∧ x.fields H = y.fields H := by
  apply frame_injective (valid_root vx) (valid_root vy)
  exact collision (List.mem_append_left _ (message_mem_transcript H x))
    (List.mem_append_right _ (message_mem_transcript H y)) (by simpa only [digest_message, message] using heq)

/-- Equal trie roots bind the complete reference trees, including duplicate leaf
    values, unless there is a collision in the finite computation transcripts. -/
theorem digest_binding (H : Hash) (x y : Trie)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (x.transcript H ++ y.transcript H))
    (heq : x.digest H = y.digest H) : x = y := by
  induction x generalizing y with
  | empty =>
      have rootEq := root_binding vx vy collision heq
      cases y with
      | empty => rfl
      | bucket k es => exact False.elim (empty_ne_bucket rootEq.1)
      | branch s l r => exact False.elim (empty_ne_branch rootEq.1)
  | bucket k es =>
      have rootEq := root_binding vx vy collision heq
      cases y with
      | empty => exact False.elim (empty_ne_bucket rootEq.1.symm)
      | bucket k' es' =>
          have h := List.cons.inj rootEq.2
          rcases h with ⟨rfl, rfl⟩
          rfl
      | branch s l r => exact False.elim (bucket_ne_branch rootEq.1)
  | branch s l r ihl ihr =>
      have rootEq := root_binding vx vy collision heq
      cases y with
      | empty => exact False.elim (empty_ne_branch rootEq.1.symm)
      | bucket k es => exact False.elim (bucket_ne_branch rootEq.1.symm)
      | branch s' l' r' =>
          have hf := rootEq.2
          simp only [fields, List.cons.injEq, and_true] at hf
          rcases hf with ⟨hs, hl, hr⟩
          have el := ihl l' vx.2.1 vy.2.1 (collision.restrict (branch_left_subset H s s' l r l' r')) hl
          have er := ihr r' vx.2.2 vy.2.2 (collision.restrict (branch_right_subset H s s' l r l' r')) hr
          have es := be32_injective hs
          rw [es, el, er]

end Trie

/-! Canonical entry order and the recursive specification. -/

abbrev Entry := Bytes × Bytes

attribute [local instance] lexOrd

noncomputable def canonicalSort {α : Type} [Ord α] (xs : List α) : List α :=
  xs.mergeSort (fun a b => (compare a b).isLE)

/-- Sorting is a canonical representation of a multiset, including multiplicity. -/
theorem canonicalSort_eq_iff_perm {α : Type} [Ord α] [Std.TransOrd α] [Std.LawfulEqOrd α]
    (xs ys : List α) : canonicalSort xs = canonicalSort ys ↔ xs.Perm ys := by
  have px : (canonicalSort xs).Perm xs := List.mergeSort_perm _ _
  have py : (canonicalSort ys).Perm ys := List.mergeSort_perm _ _
  constructor
  · intro h
    exact px.symm.trans (h ▸ py)
  · intro p
    have total : ∀ (a b : α), ((compare a b).isLE || (compare b a).isLE) = true := by
      intro a b
      have h := Std.OrientedCmp.eq_swap (cmp := compare) (a := b) (b := a)
      cases hab : compare a b <;> cases hba : compare b a <;> simp_all [Ordering.swap]
    apply List.Perm.eq_of_pairwise (fun a b _ _ hab hba => Std.LawfulEqOrd.eq_of_compare (Std.OrientedCmp.isLE_antisymm hab hba))
      (List.pairwise_mergeSort (le := fun (a b : α) => (compare a b).isLE) (fun _ _ _ => Std.TransOrd.isLE_trans) total xs)
      (List.pairwise_mergeSort (le := fun (a b : α) => (compare a b).isLE) (fun _ _ _ => Std.TransOrd.isLE_trans) total ys)
    exact px.trans (p.trans py.symm)

/-- This uses the byte-vector lexicographic order followed by pair order. -/
theorem sorted_entries_eq_iff_perm (xs ys : List Entry) :
    canonicalSort xs = canonicalSort ys ↔ xs.Perm ys := canonicalSort_eq_iff_perm xs ys

noncomputable def flatFields (ordered : Bool) (values : List Bytes) : List Bytes :=
  if ordered then values else canonicalSort values

noncomputable def flatDigest (H : Hash) (ordered : Bool) (values : List Bytes) : Bytes :=
  framedHash H (bytes "flat") (flatFields ordered values)

theorem flat_permutation_invariant (H : Hash) {xs ys : List Bytes} (p : xs.Perm ys) :
    flatDigest H false xs = flatDigest H false ys := by
  simp [flatDigest, flatFields, (canonicalSort_eq_iff_perm xs ys).2 p]

theorem flat_binding (H : Hash) (ordered : Bool) (xs ys : List Bytes)
    (vx : ValidFields (bytes "flat" :: flatFields ordered xs))
    (vy : ValidFields (bytes "flat" :: flatFields ordered ys))
    (collision : CollisionFreeOn H [frame (bytes "flat") (flatFields ordered xs), frame (bytes "flat") (flatFields ordered ys)])
    (heq : flatDigest H ordered xs = flatDigest H ordered ys) :
    if ordered then xs = ys else xs.Perm ys := by
  have eq := (frame_binding collision vx vy (by simp) (by simp) heq).2
  cases ordered with
  | false => exact (canonicalSort_eq_iff_perm xs ys).1 eq
  | true => exact eq

namespace Trie

/-- Flattening exposes the multiplicity and key/value association in a trie. -/
def flatten : Trie → List Entry
  | empty => []
  | bucket k entries => entries.map (fun e => (k, e))
  | branch _ l r => l.flatten ++ r.flatten

def keyBit (key : Bytes) (i : Nat) : Bool :=
  (key[i / 8]?.getD 0).getLsbD (7 - i % 8)

def firstDifference (left right : Bytes) : Option Nat :=
  (List.range (8 * left.length)).find? (fun i => keyBit left i != keyBit right i)

/-- All bits of a fixed-width byte key determine that key. -/
theorem keyBit_injective {left right : Bytes} (width : left.length = right.length)
    (h : ∀ i, i < 8 * left.length → keyBit left i = keyBit right i) : left = right := by
  apply List.ext_getElem width
  intro j hj hk
  apply BitVec.eq_of_getLsbD_eq
  intro b hb
  let i := 8 * j + (7 - b)
  have hi : i < 8 * left.length := by dsimp [i]; omega
  have hdiv : i / 8 = j := by dsimp [i]; omega
  have hmod : i % 8 = 7 - b := by dsimp [i]; omega
  have hbit : 7 - (7 - b) = b := by omega
  simpa [keyBit, hdiv, hmod, hbit, List.getElem?_eq_getElem hj, List.getElem?_eq_getElem hk] using h i hi

/-- Distinct fixed-width keys always have a first differing bit. -/
theorem firstDifference_exists {left right : Bytes} (width : left.length = right.length)
    (hne : left ≠ right) : ∃ p, firstDifference left right = some p := by
  cases hf : firstDifference left right with
  | some p => exact ⟨p, rfl⟩
  | none =>
      apply False.elim
      apply hne
      apply keyBit_injective width
      intro i hi
      have no := List.find?_eq_none.mp hf i (List.mem_range.mpr hi)
      simpa using no

/-- A first-difference index is within the encoded key length. -/
theorem firstDifference_lt {left right : Bytes} {p : Nat}
    (h : firstDifference left right = some p) : p < 8 * left.length := by
  have hm : p ∈ List.range (8 * left.length) := by
    have hs : ((List.range (8 * left.length)).find? (fun i => keyBit left i != keyBit right i)).isSome = true := by
      rw [show (List.range (8 * left.length)).find? (fun i => keyBit left i != keyBit right i) = some p from h]
      rfl
    have mem := List.get_find?_mem hs
    have hf : (List.range (8 * left.length)).find? (fun i => keyBit left i != keyBit right i) = some p := h
    simpa [hf] using mem
  exact List.mem_range.mp hm

/-- An executable recursive specification: on sorted, fixed-width entries, split
    at the first bit on which the smallest and largest keys differ. Fuel bounds
    recursion; invalid splits fail explicitly. -/
def build : Nat → List Entry → Option Trie
  | 0, _ => none
  | _ + 1, [] => some empty
  | fuel + 1, x :: xs =>
    if (x :: xs).all (fun e => e.1 == x.1) then
      some (bucket x.1 ((x :: xs).map Prod.snd))
    else
      match firstDifference x.1 ((x :: xs).getLast?.getD x).1 with
      | none => none
      | some p =>
        let zero := fun e : Entry => !keyBit e.1 p
        let l := (x :: xs).takeWhile zero
        let r := (x :: xs).dropWhile zero
        if l.isEmpty || r.isEmpty || p >= 2^32 then none
        else
          match build fuel l, build fuel r with
          | some lt, some rt => some (branch (BitVec.ofNat 32 p) lt rt)
          | _, _ => none

private theorem bucket_flatten {xs : List Entry} {k : Bytes}
    (h : xs.all (fun e => e.1 == k) = true) : (bucket k (xs.map Prod.snd)).flatten = xs := by
  simp only [flatten, List.map_map]
  calc
    xs.map ((fun e => (k, e)) ∘ Prod.snd) = xs.map id := by
      apply List.map_congr_left
      intro e he
      have hk := beq_iff_eq.1 (List.all_eq_true.1 h e he)
      exact Prod.ext hk.symm rfl
    _ = xs := by simp

/-- A successful recursive construction preserves every input entry in order. -/
theorem build_flatten (fuel : Nat) (xs : List Entry) (t : Trie)
    (h : build fuel xs = some t) : t.flatten = xs := by
  induction fuel generalizing xs t with
  | zero => simp [build] at h
  | succ fuel ih =>
    cases xs with
    | nil =>
      simp [build] at h
      subst t
      rfl
    | cons x xs =>
      simp only [build] at h
      split at h
      · rename_i hall
        have ht : bucket x.1 ((x :: xs).map Prod.snd) = t := Option.some.inj h
        rw [← ht]
        exact bucket_flatten hall
      · split at h
        · contradiction
        · rename_i p hp
          split at h
          · contradiction
          · split at h
            · rename_i lt rt hl hr
              have ht : branch (BitVec.ofNat 32 p) lt rt = t := Option.some.inj h
              rw [← ht, flatten, ih _ _ hl, ih _ _ hr, List.takeWhile_append_dropWhile]
            · contradiction

noncomputable def canonicalTrie (xs : List Entry) : Option Trie :=
  build (xs.length + 1) (canonicalSort xs)

/-- Canonical trie construction is invariant under permutations of entries. -/
theorem canonicalTrie_permutation {xs ys : List Entry} (p : xs.Perm ys) :
    canonicalTrie xs = canonicalTrie ys := by
  unfold canonicalTrie
  rw [p.length_eq, (sorted_entries_eq_iff_perm xs ys).2 p]

/-- Root equality for successfully built canonical tries binds the entry multiset
    under the local collision assumption. -/
theorem canonicalTrie_binding (H : Hash) (xs ys : List Entry) (x y : Trie)
    (hx : canonicalTrie xs = some x) (hy : canonicalTrie ys = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (x.transcript H ++ y.transcript H))
    (heq : x.digest H = y.digest H) : xs.Perm ys := by
  have same := digest_binding H x y vx vy collision heq
  have fx := build_flatten _ _ _ hx
  have fy := build_flatten _ _ _ hy
  exact (sorted_entries_eq_iff_perm xs ys).1 (fx.symm.trans ((congrArg flatten same).trans fy))

end Trie

/-! Streaming stack conservation, before hashing the constructed tree. -/

namespace Trie

structure Pending where
  split : BitVec 32
  left : Trie

def finishStack : List Pending → Trie → Trie
  | [], current => current
  | p :: rest, current => finishStack rest (branch p.split p.left current)

def closeStack (split : BitVec 32) : List Pending → Trie → List Pending × Trie
  | [], current => ([], current)
  | p :: rest, current =>
      if p.split.toNat ≥ split.toNat then
        closeStack split rest (branch p.split p.left current)
      else (p :: rest, current)

/-- Closing completed branches does not alter the completed tree. -/
theorem closeStack_preserves_tree (split : BitVec 32) (stack : List Pending) (current : Trie) :
    let closed := closeStack split stack current
    finishStack closed.1 closed.2 = finishStack stack current := by
  induction stack generalizing current with
  | nil => rfl
  | cons p rest ih =>
    simp only [closeStack]
    split
    · simpa only [finishStack] using ih (branch p.split p.left current)
    · rfl

private theorem finishStack_congr_flatten (stack : List Pending) (a b : Trie)
    (h : a.flatten = b.flatten) : (finishStack stack a).flatten = (finishStack stack b).flatten := by
  induction stack generalizing a b with
  | nil => exact h
  | cons p rest ih =>
      simp only [finishStack]
      apply ih
      simp only [flatten, h]

/-- Finishing pending branches prepends their finalized left subtrees in
    right-spine order, leaving the current tree as the rightmost suffix. -/
theorem finishStack_flatten_append (stack : List Pending) (current next : Trie)
    (split : BitVec 32) :
    (finishStack stack (branch split current next)).flatten =
    (finishStack stack current).flatten ++ next.flatten := by
  induction stack generalizing current with
  | nil => rfl
  | cons p rest ih =>
      simp only [finishStack]
      rw [← ih (branch p.split p.left current)]
      apply finishStack_congr_flatten
      simp [flatten, List.append_assoc]

/-- One streaming-stack step preserves all prior entries and appends the new
    complete leaf bucket. No collision assumption is needed for conservation. -/
theorem streaming_step_preserves_entries (split : BitVec 32) (stack : List Pending)
    (current next : Trie) :
    let closed := closeStack split stack current
    (finishStack (⟨split, closed.2⟩ :: closed.1) next).flatten =
      (finishStack stack current).flatten ++ next.flatten := by
  dsimp only
  rw [finishStack, finishStack_flatten_append, closeStack_preserves_tree]

/-- A pending-stack split grows deeper toward the head (the top of the stack). -/
def StackOrdered (stack : List Pending) : Prop :=
  stack.Pairwise (fun a b => b.split.toNat < a.split.toNat)

def CanWrap (split : BitVec 32) : Trie → Prop
  | branch p _ _ => split.toNat ≤ p.toNat
  | _ => True

/-- Recursive rightmost insertion into a reference tree, with the split bit of
    the old rightmost and new keys supplied by the sorted-key iterator. -/
def extendRight (split : BitVec 32) (next : Trie) : Trie → Trie
  | branch p l r =>
    if p.toNat < split.toNat then branch p l (extendRight split next r)
    else branch split (branch p l r) next
  | current => branch split current next

private theorem closeStack_ordered (split : BitVec 32) (stack : List Pending) (current : Trie)
    (ordered : StackOrdered stack) : StackOrdered (closeStack split stack current).1 := by
  induction stack generalizing current with
  | nil => exact List.Pairwise.nil
  | cons p rest ih =>
      simp only [closeStack]
      split
      · exact ih _ (List.pairwise_cons.mp ordered).2
      · exact ordered

private theorem closeStack_allLess (split : BitVec 32) (stack : List Pending) (current : Trie)
    (ordered : StackOrdered stack) : ∀ p ∈ (closeStack split stack current).1, p.split.toNat < split.toNat := by
  induction stack generalizing current with
  | nil => simp [closeStack]
  | cons p rest ih =>
      simp only [closeStack]
      split
      · exact ih _ (List.pairwise_cons.mp ordered).2
      · rename_i h
        intro q hq
        rcases List.mem_cons.mp hq with rfl | hq
        · omega
        · have hl := (List.pairwise_cons.mp ordered).1 q hq
          omega

private theorem closeStack_canWrap (split : BitVec 32) (stack : List Pending) (current : Trie)
    (canWrap : CanWrap split current) : CanWrap split (closeStack split stack current).2 := by
  induction stack generalizing current with
  | nil => exact canWrap
  | cons p rest ih =>
      simp only [closeStack]
      split
      · rename_i h
        exact ih _ h
      · exact canWrap

private theorem extendRight_canWrap (split : BitVec 32) (current next : Trie)
    (h : CanWrap split current) : extendRight split next current = branch split current next := by
  cases current with
  | empty => rfl
  | bucket k es => rfl
  | branch p l r =>
      simp only [CanWrap] at h
      simp [extendRight, Nat.not_lt.mpr h]

private theorem extendRight_finishStack (split : BitVec 32) (stack : List Pending) (current next : Trie)
    (less : ∀ p ∈ stack, p.split.toNat < split.toNat) :
    extendRight split next (finishStack stack current) = finishStack stack (extendRight split next current) := by
  induction stack generalizing current with
  | nil => rfl
  | cons p rest ih =>
      simp only [finishStack]
      rw [ih _ (fun q hq => less q (List.mem_cons_of_mem p hq))]
      simp [extendRight, less p (by simp)]

/-- The compressed trie streaming step is exactly recursive right-edge insertion
    on a well-ordered pending stack, given the next adjacent-key split. -/
theorem streaming_step_matches_right_extension (split : BitVec 32) (stack : List Pending)
    (current next : Trie) (ordered : StackOrdered stack) (canWrap : CanWrap split current) :
    let closed := closeStack split stack current
    finishStack (⟨split, closed.2⟩ :: closed.1) next = extendRight split next (finishStack stack current) := by
  dsimp only
  rw [← closeStack_preserves_tree split stack current]
  rw [extendRight_finishStack split _ _ _ (closeStack_allLess split stack current ordered)]
  rw [extendRight_canWrap split _ _ (closeStack_canWrap split stack current canWrap)]
  rfl

/-- A streaming stack step reestablishes the strict split ordering invariant. -/
theorem streaming_step_ordered (split : BitVec 32) (stack : List Pending) (current : Trie)
    (ordered : StackOrdered stack) :
    let closed := closeStack split stack current
    StackOrdered (⟨split, closed.2⟩ :: closed.1) := by
  dsimp only
  exact List.Pairwise.cons (closeStack_allLess split stack current ordered)
    (closeStack_ordered split stack current ordered)

structure LeafBucket where
  key : Bytes
  values : List Bytes

def LeafBucket.tree (bucket : LeafBucket) : Trie := Trie.bucket bucket.key bucket.values

/-- Model of the reducer after consecutive equal-key entries have been grouped
    into leaf buckets. Each next bucket carries its adjacent-key split bit. -/
def reduceBuckets (stack : List Pending) (current : LeafBucket) : List (BitVec 32 × LeafBucket) → Trie
  | [] => finishStack stack current.tree
  | (split, next) :: rest =>
      let closed := closeStack split stack current.tree
      reduceBuckets (⟨split, closed.2⟩ :: closed.1) next rest

def extendBuckets (current : Trie) : List (BitVec 32 × LeafBucket) → Trie
  | [] => current
  | (split, next) :: rest => extendBuckets (extendRight split next.tree current) rest

/-- For every batch of leaf buckets and split bits, the well-ordered streaming
    stack computes the same tree as recursive right-edge insertion. The
    validity of the adjacent-key split sequence is a separate obligation. -/
theorem reduceBuckets_eq_extendBuckets (stack : List Pending) (current : LeafBucket)
    (steps : List (BitVec 32 × LeafBucket)) (ordered : StackOrdered stack) :
    reduceBuckets stack current steps = extendBuckets (finishStack stack current.tree) steps := by
  induction steps generalizing stack current with
  | nil => rfl
  | cons head rest ih =>
      rcases head with ⟨split, next⟩
      simp only [reduceBuckets, extendBuckets]
      rw [ih _ _ (streaming_step_ordered split stack current.tree ordered)]
      rw [streaming_step_matches_right_extension split stack current.tree next.tree ordered (by trivial)]

/-! Hash-only evaluation of the reducer. The Rust stack stores digests, not trees. -/

abbrev DigestPending := BitVec 32 × Bytes

def Pending.toDigest (H : Hash) (pending : Pending) : DigestPending :=
  (pending.split, pending.left.digest H)

def branchDigest (H : Hash) (split : BitVec 32) (left right : Bytes) : Bytes :=
  framedHash H (bytes "trie-branch") [be32 split, left, right]

def finishDigestStack (H : Hash) : List DigestPending → Bytes → Bytes
  | [], current => current
  | p :: rest, current => finishDigestStack H rest (branchDigest H p.1 p.2 current)

def closeDigestStack (H : Hash) (split : BitVec 32) : List DigestPending → Bytes → List DigestPending × Bytes
  | [], current => ([], current)
  | p :: rest, current =>
      if p.1.toNat ≥ split.toNat then
        closeDigestStack H split rest (branchDigest H p.1 p.2 current)
      else (p :: rest, current)

theorem finishStack_digest (H : Hash) (stack : List Pending) (current : Trie) :
    (finishStack stack current).digest H = finishDigestStack H (stack.map (Pending.toDigest H)) (current.digest H) := by
  induction stack generalizing current with
  | nil => rfl
  | cons p rest ih =>
      simp only [finishStack, List.map_cons, finishDigestStack]
      exact ih (branch p.split p.left current)

theorem closeStack_digest (H : Hash) (split : BitVec 32) (stack : List Pending) (current : Trie) :
    let closed := closeStack split stack current
    (closed.1.map (Pending.toDigest H), closed.2.digest H) =
      closeDigestStack H split (stack.map (Pending.toDigest H)) (current.digest H) := by
  induction stack generalizing current with
  | nil => rfl
  | cons p rest ih =>
      simp only [closeStack, List.map_cons, closeDigestStack, Pending.toDigest]
      split
      · exact ih (branch p.split p.left current)
      · rfl

def reduceDigestBuckets (H : Hash) (stack : List DigestPending) (current : LeafBucket) : List (BitVec 32 × LeafBucket) → Bytes
  | [] => finishDigestStack H stack (current.tree.digest H)
  | (split, next) :: rest =>
      let closed := closeDigestStack H split stack (current.tree.digest H)
      reduceDigestBuckets H ((split, closed.2) :: closed.1) next rest

/-- Evaluating each branch as it closes is exactly equivalent to constructing
    the tree and hashing it recursively. This models the hash-only Rust stack. -/
theorem reduceBuckets_digest (H : Hash) (stack : List Pending) (current : LeafBucket)
    (steps : List (BitVec 32 × LeafBucket)) :
    (reduceBuckets stack current steps).digest H = reduceDigestBuckets H (stack.map (Pending.toDigest H)) current steps := by
  induction steps generalizing stack current with
  | nil => exact finishStack_digest H stack current.tree
  | cons step rest ih =>
      rcases step with ⟨split, next⟩
      simp only [reduceBuckets, reduceDigestBuckets]
      rw [ih]
      have closeEq := closeStack_digest H split stack current.tree
      have leftEq := congrArg Prod.fst closeEq
      have rightEq := congrArg Prod.snd closeEq
      simp only [List.map_cons, Pending.toDigest] at *
      rw [leftEq, rightEq]


/-! The sorted-entry streaming construction used by the implementation. -/

def groupBuckets : Nat → List Entry → Option (List LeafBucket)
  | 0, [] => some []
  | 0, _ :: _ => none
  | _ + 1, [] => some []
  | fuel + 1, x :: xs =>
      let same := fun e : Entry => e.1 == x.1
      let group := (x :: xs).takeWhile same
      let rest := (x :: xs).dropWhile same
      (groupBuckets fuel rest).map (fun buckets => ⟨x.1, group.map Prod.snd⟩ :: buckets)

theorem groupBuckets_flatten (fuel : Nat) (xs : List Entry) (buckets : List LeafBucket)
    (h : groupBuckets fuel xs = some buckets) :
    buckets.flatMap (fun b => b.tree.flatten) = xs := by
  induction fuel generalizing xs buckets with
  | zero =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; rfl
      | cons _ _ => simp [groupBuckets] at h
  | succ fuel ih =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; rfl
      | cons x xs =>
          simp only [groupBuckets] at h
          generalize hrest : groupBuckets fuel ((x :: xs).dropWhile fun e => e.1 == x.1) = result at h
          cases result with
          | none => simp at h
          | some rest =>
              simp only [Option.map_some, Option.some.injEq] at h
              subst buckets
              simp only [List.flatMap_cons, LeafBucket.tree]
              have hr := ih _ _ hrest
              simp only [LeafBucket.tree] at hr
              rw [bucket_flatten (List.all_takeWhile), hr, List.takeWhile_append_dropWhile]

theorem groupBuckets_total (fuel : Nat) (xs : List Entry) (enough : xs.length ≤ fuel) :
    ∃ buckets, groupBuckets fuel xs = some buckets := by
  induction fuel generalizing xs with
  | zero =>
      cases xs with
      | nil => exact ⟨[], rfl⟩
      | cons _ _ => simp at enough
  | succ fuel ih =>
      cases xs with
      | nil => exact ⟨[], rfl⟩
      | cons x xs =>
          have remaining : ((x :: xs).dropWhile (fun e => e.1 == x.1)).length ≤ fuel := by
            rw [List.dropWhile_cons]
            simp only [beq_self_eq_true, ite_true]
            have le := (List.dropWhile_sublist (l := xs) (fun e => e.1 == x.1)).length_le
            simp at enough
            omega
          obtain ⟨rest, hr⟩ := ih _ remaining
          exact ⟨⟨x.1, ((x :: xs).takeWhile (fun e => e.1 == x.1)).map Prod.snd⟩ :: rest,
            by simp only [groupBuckets, hr, Option.map_some]⟩

private theorem dropWhile_head_false {α : Type} (p : α → Bool) (xs : List α)
    (x : α) (rest : List α) (h : xs.dropWhile p = x :: rest) : p x = false := by
  induction xs with
  | nil => simp at h
  | cons y ys ih =>
      rw [List.dropWhile_cons] at h
      split at h
      · exact ih h
      · rename_i hp
        have eq := (List.cons.inj h).1
        subst x
        simpa using hp

private theorem groupBuckets_head {fuel : Nat} {xs : List Entry} {b : LeafBucket} {bs : List LeafBucket}
    (h : groupBuckets fuel xs = some (b :: bs)) : ∃ x rest, xs = x :: rest ∧ b.key = x.1 := by
  cases fuel with
  | zero => cases xs <;> simp [groupBuckets] at h
  | succ fuel =>
      cases xs with
      | nil => simp [groupBuckets] at h
      | cons x xs =>
          simp only [groupBuckets] at h
          generalize hr : groupBuckets fuel ((x :: xs).dropWhile fun e => e.1 == x.1) = result at h
          cases result with
          | none => simp at h
          | some rest =>
              simp only [Option.map_some, Option.some.injEq, List.cons.injEq] at h
              exact ⟨x, xs, rfl, congrArg LeafBucket.key h.1.symm⟩

def AdjacentValid (width : Nat) (previous : Bytes) : List LeafBucket → Prop
  | [] => True
  | b :: bs => previous ≠ b.key ∧ b.key.length = width ∧ AdjacentValid width b.key bs

def BucketsValid (width : Nat) : List LeafBucket → Prop
  | [] => True
  | b :: bs => b.key.length = width ∧ AdjacentValid width b.key bs

private theorem groupBuckets_valid (fuel : Nat) (xs : List Entry) (buckets : List LeafBucket)
    (width : Nat) (keys : ∀ e ∈ xs, e.1.length = width)
    (h : groupBuckets fuel xs = some buckets) : BucketsValid width buckets := by
  induction fuel generalizing xs buckets with
  | zero =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; trivial
      | cons _ _ => simp [groupBuckets] at h
  | succ fuel ih =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; trivial
      | cons x xs =>
          simp only [groupBuckets] at h
          generalize hr : groupBuckets fuel ((x :: xs).dropWhile fun e => e.1 == x.1) = result at h
          cases result with
          | none => simp at h
          | some rest =>
              simp only [Option.map_some, Option.some.injEq] at h
              subst buckets
              have headWidth := keys x (by simp)
              have restValid := ih _ _ (fun e he => keys e ((List.dropWhile_sublist _).subset he)) hr
              cases rest with
              | nil => exact ⟨headWidth, trivial⟩
              | cons b bs =>
                  obtain ⟨y, ys, hdrop, hkey⟩ := groupBuckets_head hr
                  have different := dropWhile_head_false (fun e : Entry => e.1 == x.1) (x :: xs) y ys hdrop
                  have ne : x.1 ≠ b.key := by
                    intro eq
                    rw [hkey] at eq
                    simp [← eq] at different
                  exact ⟨headWidth, ne, restValid.1, restValid.2⟩

def adjacentSteps (previous : Bytes) : List LeafBucket → Option (List (BitVec 32 × LeafBucket))
  | [] => some []
  | b :: rest =>
      match firstDifference previous b.key with
      | none => none
      | some p =>
          if p >= 2^32 then none
          else (adjacentSteps b.key rest).map (fun tail => (BitVec.ofNat 32 p, b) :: tail)

theorem adjacentSteps_buckets (previous : Bytes) (buckets : List LeafBucket)
    (steps : List (BitVec 32 × LeafBucket)) (h : adjacentSteps previous buckets = some steps) :
    steps.map Prod.snd = buckets := by
  induction buckets generalizing previous steps with
  | nil => simp [adjacentSteps] at h; subst steps; rfl
  | cons b rest ih =>
      simp only [adjacentSteps] at h
      split at h
      · contradiction
      · split at h
        · contradiction
        · generalize ht : adjacentSteps b.key rest = result at h
          cases result with
          | none => simp at h
          | some tail =>
              simp only [Option.map_some, Option.some.injEq] at h
              subst steps
              simp [ih _ _ ht]

theorem reduceBuckets_flatten (stack : List Pending) (current : LeafBucket)
    (steps : List (BitVec 32 × LeafBucket)) : (reduceBuckets stack current steps).flatten =
      (finishStack stack current.tree).flatten ++ steps.flatMap (fun step => step.2.tree.flatten) := by
  induction steps generalizing stack current with
  | nil => simp [reduceBuckets]
  | cons step rest ih =>
      rcases step with ⟨split, next⟩
      simp only [reduceBuckets, List.flatMap_cons]
      rw [ih, streaming_step_preserves_entries]
      simp [List.append_assoc]

theorem adjacentSteps_total (width : Nat) (previous : Bytes) (buckets : List LeafBucket)
    (hwidth : previous.length = width) (fits : 8 * width ≤ 2^32)
    (valid : AdjacentValid width previous buckets) : ∃ steps, adjacentSteps previous buckets = some steps := by
  induction buckets generalizing previous with
  | nil => exact ⟨[], rfl⟩
  | cons b bs ih =>
      obtain ⟨p, hp⟩ := firstDifference_exists (hwidth.trans valid.2.1.symm) valid.1
      have hpLt := firstDifference_lt hp
      have hpFits : ¬ p ≥ 2^32 := by omega
      obtain ⟨tail, ht⟩ := ih b.key valid.2.1 valid.2.2
      exact ⟨(BitVec.ofNat 32 p, b) :: tail, by simp [adjacentSteps, hp, hpFits, ht]⟩

/-- Canonical construction with grouping, adjacent-key split indices and the
    streaming stack, rather than recursive partitioning of the input list. -/
noncomputable def canonicalStreamingTrie (entries : List Entry) : Option Trie := do
  let buckets ← groupBuckets entries.length (canonicalSort entries)
  match buckets with
  | [] => some empty
  | current :: rest =>
      let steps ← adjacentSteps current.key rest
      some (reduceBuckets [] current steps)

/-- Fixed-width routing keys with representable split positions always produce
    a streaming trie. No collision assumption or sorted-input precondition is
    needed: canonical sorting and duplicate grouping precede the reducer. -/
theorem canonicalStreamingTrie_total (entries : List Entry) (width : Nat)
    (keys : ∀ e ∈ entries, e.1.length = width) (fits : 8 * width ≤ 2^32) :
    ∃ t, canonicalStreamingTrie entries = some t := by
  have sortedLen : (canonicalSort entries).length = entries.length := List.length_mergeSort _
  obtain ⟨buckets, hb⟩ := groupBuckets_total entries.length (canonicalSort entries) (by omega)
  have sortedKeys : ∀ e ∈ canonicalSort entries, e.1.length = width :=
    fun e he => keys e ((List.mergeSort_perm _ _).subset he)
  have valid := groupBuckets_valid _ _ _ width sortedKeys hb
  cases buckets with
  | nil => exact ⟨empty, by simp [canonicalStreamingTrie, hb]⟩
  | cons b bs =>
      obtain ⟨steps, hs⟩ := adjacentSteps_total width b.key bs valid.1 fits valid.2
      exact ⟨reduceBuckets [] b steps, by simp [canonicalStreamingTrie, hb, hs]⟩

private theorem valid_branch (H : Hash) (bound : BoundedHash H) (p : BitVec 32) (l r : Trie)
    (vl : l.Valid H) (vr : r.Valid H) : (branch p l r).Valid H := by
  refine ⟨?_, vl, vr⟩
  intro x hx
  simp only [tag, fields, List.mem_cons, List.not_mem_nil, or_false] at hx
  rcases hx with rfl | rfl | rfl | rfl
  · decide
  · simp
  · rw [digest_message]; exact bound _
  · rw [digest_message]; exact bound _

private theorem valid_groupBuckets (H : Hash) (fuel : Nat) (xs : List Entry) (buckets : List LeafBucket)
    (bounded : ∀ e ∈ xs, e.1.length < 2^64 ∧ e.2.length < 2^64)
    (h : groupBuckets fuel xs = some buckets) : ∀ b ∈ buckets, b.tree.Valid H := by
  induction fuel generalizing xs buckets with
  | zero =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; simp
      | cons _ _ => simp [groupBuckets] at h
  | succ fuel ih =>
      cases xs with
      | nil => simp [groupBuckets] at h; subst buckets; simp
      | cons x xs =>
          simp only [groupBuckets] at h
          generalize hr : groupBuckets fuel ((x :: xs).dropWhile fun e => e.1 == x.1) = result at h
          cases result with
          | none => simp at h
          | some rest =>
              simp only [Option.map_some, Option.some.injEq] at h
              subst buckets
              intro b hb
              rcases List.mem_cons.mp hb with rfl | hb
              · simp only [LeafBucket.tree, Valid, tag, fields]
                intro v hv
                simp only [List.mem_cons] at hv
                rcases hv with rfl | rfl | hv
                · decide
                · exact (bounded x (by simp)).1
                · obtain ⟨e, he, rfl⟩ := List.mem_map.mp hv
                  exact (bounded e ((List.takeWhile_sublist _).subset he)).2
              · exact ih _ _ (fun e he => bounded e ((List.dropWhile_sublist _).subset he)) hr b hb

private def ValidStack (H : Hash) (stack : List Pending) : Prop := ∀ p ∈ stack, p.left.Valid H

private theorem valid_finishStack (H : Hash) (bound : BoundedHash H) (stack : List Pending) (current : Trie)
    (vs : ValidStack H stack) (vc : current.Valid H) : (finishStack stack current).Valid H := by
  induction stack generalizing current with
  | nil => exact vc
  | cons p rest ih =>
      apply ih _ (fun q hq => vs q (List.mem_cons_of_mem p hq))
      exact valid_branch H bound p.split p.left current (vs p (by simp)) vc

private theorem valid_closeStack (H : Hash) (bound : BoundedHash H) (split : BitVec 32)
    (stack : List Pending) (current : Trie) (vs : ValidStack H stack) (vc : current.Valid H) :
    ValidStack H (closeStack split stack current).1 ∧ ((closeStack split stack current).2).Valid H := by
  induction stack generalizing current with
  | nil => exact ⟨vs, vc⟩
  | cons p rest ih =>
      simp only [closeStack]
      split
      · exact ih _ (fun q hq => vs q (List.mem_cons_of_mem p hq))
          (valid_branch H bound p.split p.left current (vs p (by simp)) vc)
      · exact ⟨vs, vc⟩

private theorem valid_reduceBuckets (H : Hash) (bound : BoundedHash H) (stack : List Pending)
    (current : LeafBucket) (steps : List (BitVec 32 × LeafBucket))
    (vs : ValidStack H stack) (vc : current.tree.Valid H)
    (vsteps : ∀ step ∈ steps, step.2.tree.Valid H) : (reduceBuckets stack current steps).Valid H := by
  induction steps generalizing stack current with
  | nil => exact valid_finishStack H bound stack current.tree vs vc
  | cons step rest ih =>
      rcases step with ⟨split, next⟩
      simp only [reduceBuckets]
      have closed := valid_closeStack H bound split stack current.tree vs vc
      apply ih _ next _ (vsteps (split, next) (by simp)) (fun st hs => vsteps st (List.mem_cons_of_mem _ hs))
      intro p hp
      rcases List.mem_cons.mp hp with rfl | hp
      · exact closed.2
      · exact closed.1 p hp

/-- Fixed-size, representable entries and hash outputs make every successful
    streaming trie construction well-formed for framed hashing. -/
theorem canonicalStreamingTrie_valid (H : Hash) (bound : BoundedHash H)
    (entries : List Entry) (t : Trie)
    (bounded : ∀ e ∈ entries, e.1.length < 2^64 ∧ e.2.length < 2^64)
    (h : canonicalStreamingTrie entries = some t) : t.Valid H := by
  unfold canonicalStreamingTrie at h
  generalize hb : groupBuckets entries.length (canonicalSort entries) = result at h
  cases result with
  | none => simp at h
  | some buckets =>
      have allValid := valid_groupBuckets H _ _ _
        (fun e he => bounded e ((List.mergeSort_perm _ _).subset he)) hb
      cases buckets with
      | nil =>
          simp at h
          subst t
          intro x hx
          simp [tag, fields] at hx
          subst x
          decide
      | cons current rest =>
          change (adjacentSteps current.key rest).bind (fun steps => some (reduceBuckets [] current steps)) = some t at h
          generalize hs : adjacentSteps current.key rest = result at h
          cases result with
          | none => contradiction
          | some steps =>
              simp only [Option.bind_some, Option.some.injEq] at h
              subst t
              have hr := adjacentSteps_buckets _ _ _ hs
              apply valid_reduceBuckets H bound [] current steps (by simp [ValidStack]) (allValid current (by simp))
              intro step hstep
              apply allValid
              apply List.mem_cons_of_mem
              rw [← hr]
              exact List.mem_map.mpr ⟨step, hstep, rfl⟩

theorem canonicalStreamingTrie_flatten (entries : List Entry) (t : Trie)
    (h : canonicalStreamingTrie entries = some t) : t.flatten = canonicalSort entries := by
  unfold canonicalStreamingTrie at h
  generalize hb : groupBuckets entries.length (canonicalSort entries) = result at h
  cases result with
  | none => simp at h
  | some buckets =>
      have grouped := groupBuckets_flatten _ _ _ hb
      cases buckets with
      | nil =>
          simp at h
          subst t
          exact grouped
      | cons current rest =>
          change (adjacentSteps current.key rest).bind (fun steps => some (reduceBuckets [] current steps)) = some t at h
          generalize hs : adjacentSteps current.key rest = result at h
          cases result with
          | none => contradiction
          | some steps =>
              simp only [Option.bind_some, Option.some.injEq] at h
              subst t
              rw [reduceBuckets_flatten]
              simp only [finishStack]
              have hr := adjacentSteps_buckets _ _ _ hs
              rw [← List.flatMap_map Prod.snd (fun b : LeafBucket => b.tree.flatten), hr]
              exact grouped

/-- The sorted-entry streaming builder depends on the multiset, including
    multiplicity, not on the input entry order. -/
theorem canonicalStreamingTrie_permutation {xs ys : List Entry} (p : xs.Perm ys) :
    canonicalStreamingTrie xs = canonicalStreamingTrie ys := by
  unfold canonicalStreamingTrie
  rw [p.length_eq, (sorted_entries_eq_iff_perm xs ys).2 p]

/-- A successfully computed streaming trie root binds the input multiset. -/
theorem canonicalStreamingTrie_binding (H : Hash) (xs ys : List Entry) (x y : Trie)
    (hx : canonicalStreamingTrie xs = some x) (hy : canonicalStreamingTrie ys = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (x.transcript H ++ y.transcript H))
    (heq : x.digest H = y.digest H) : xs.Perm ys := by
  have same := digest_binding H x y vx vy collision heq
  have fx := canonicalStreamingTrie_flatten xs x hx
  have fy := canonicalStreamingTrie_flatten ys y hy
  exact (sorted_entries_eq_iff_perm xs ys).1 (fx.symm.trans ((congrArg flatten same).trans fy))

end Trie

/-! Entry, container, and artifact binding. -/

structure Spec where
  version : BitVec 32
  format : Bytes
  mode : Bytes
  aggregation : Bytes
  algorithm : Bytes
  deriving DecidableEq, Repr

def artifactFields (spec : Spec) (root : Bytes) : List Bytes :=
  [be32 spec.version, spec.format, spec.mode, spec.aggregation, spec.algorithm, root]

def artifactDigest (H : Hash) (spec : Spec) (root : Bytes) : Bytes :=
  framedHash H (bytes "artifact") (artifactFields spec root)

def containerFields (count : BitVec 64) (aggregate : Bytes) : List Bytes := [be64 count, aggregate]

def containerDigest (H : Hash) (kind : Bytes) (count : BitVec 64) (aggregate : Bytes) : Bytes :=
  framedHash H kind (containerFields count aggregate)

def entryValue (H : Hash) (identity digest : Bytes) : Bytes := framedHash H (bytes "entry") [identity, digest]

def identityKey (H : Hash) (identity : Bytes) : Bytes := framedHash H (bytes "trie-identity") [identity]

def positionKey (H : Hash) (position : BitVec 64) : Bytes := framedHash H (bytes "trie-position") [be64 position]

/-- Equal artifact hashes commit to the complete specification and root digest. -/
theorem artifact_binding {H : Hash} {inputs : List Bytes} {s t : Spec} {x y : Bytes}
    (collision : CollisionFreeOn H inputs)
    (vx : ValidFields (bytes "artifact" :: artifactFields s x))
    (vy : ValidFields (bytes "artifact" :: artifactFields t y))
    (hx : frame (bytes "artifact") (artifactFields s x) ∈ inputs)
    (hy : frame (bytes "artifact") (artifactFields t y) ∈ inputs)
    (h : artifactDigest H s x = artifactDigest H t y) : s = t ∧ x = y := by
  have fieldsEq := (frame_binding collision vx vy hx hy h).2
  simp only [artifactFields, List.cons.injEq, and_true] at fieldsEq
  rcases fieldsEq with ⟨hv, hf, hm, ha, hh, hr⟩
  have hv' := be32_injective hv
  cases s
  cases t
  simp_all

/-- Equal container hashes bind kind, count, and aggregate. -/
theorem container_binding {H : Hash} {inputs : List Bytes} {kind kind' : Bytes}
    {n m : BitVec 64} {x y : Bytes} (collision : CollisionFreeOn H inputs)
    (vx : ValidFields (kind :: containerFields n x))
    (vy : ValidFields (kind' :: containerFields m y))
    (hx : frame kind (containerFields n x) ∈ inputs)
    (hy : frame kind' (containerFields m y) ∈ inputs)
    (h : containerDigest H kind n x = containerDigest H kind' m y) :
    kind = kind' ∧ n = m ∧ x = y := by
  rcases frame_binding collision vx vy hx hy h with ⟨hk, hf⟩
  simp only [containerFields, List.cons.injEq, and_true] at hf
  exact ⟨hk, be64_injective hf.1, hf.2⟩

/-- Entry hashes bind identity to the child digest, not just the child digest. -/
theorem entry_binding {H : Hash} {inputs : List Bytes} {i j x y : Bytes}
    (collision : CollisionFreeOn H inputs)
    (vx : ValidFields [bytes "entry", i, x]) (vy : ValidFields [bytes "entry", j, y])
    (hx : frame (bytes "entry") [i, x] ∈ inputs)
    (hy : frame (bytes "entry") [j, y] ∈ inputs)
    (h : entryValue H i x = entryValue H j y) : i = j ∧ x = y := by
  simpa only [List.cons.injEq, and_true] using (frame_binding collision vx vy hx hy h).2

/-- A collision-free position key identifies exactly one source ordinal. -/
theorem position_binding {H : Hash} {inputs : List Bytes} {i j : BitVec 64}
    (collision : CollisionFreeOn H inputs)
    (hx : frame (bytes "trie-position") [be64 i] ∈ inputs)
    (hy : frame (bytes "trie-position") [be64 j] ∈ inputs)
    (h : positionKey H i = positionKey H j) : i = j := by
  have valid (n : BitVec 64) : ValidFields [bytes "trie-position", be64 n] := by
    intro x hx
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hx
    rcases hx with rfl | rfl
    · decide
    · simp
  have eq := (frame_binding collision (valid i) (valid j) hx hy h).2
  exact be64_injective (List.cons.inj eq).1

/-- Reflecting a permutation through a locally injective mapping preserves
    multiplicities, even without global injectivity of the mapping. -/
theorem perm_of_map_perm_on {α β : Type} (f : α → β) (xs ys : List α)
    (injectiveOn : ∀ a ∈ xs, ∀ b ∈ ys, f a = f b → a = b)
    (h : (xs.map f).Perm (ys.map f)) : xs.Perm ys := by
  induction xs generalizing ys with
  | nil =>
      have len := h.length_eq
      simp at len
      cases ys <;> simp_all
  | cons a xs ih =>
      have mem : f a ∈ ys.map f := h.mem_iff.mp (by simp)
      obtain ⟨b, hb, heq⟩ := List.mem_map.mp mem
      have eq : a = b := injectiveOn a (by simp) b hb heq.symm
      subst b
      obtain ⟨l, r, rfl⟩ := List.append_of_mem hb
      have move : (l ++ a :: r).Perm (a :: (l ++ r)) := List.perm_middle
      have tail : (xs.map f).Perm ((l ++ r).map f) := by
        apply List.Perm.cons_inv (a := f a)
        simpa using h.trans (move.map f)
      have rest : xs.Perm (l ++ r) := ih (l ++ r)
        (fun x hx y hy hxy => injectiveOn x (by simp [hx]) y (by
          simp only [List.mem_append, List.mem_cons] at hy ⊢
          rcases hy with h | h
          · exact Or.inl h
          · exact Or.inr (Or.inr h)) hxy) tail
      exact (rest.cons a).trans move.symm

/-- Commit the normalized FASTA sequence, using the exact streaming domain. -/
def fastaSequenceMessage (s : Bytes) : Bytes := domainPrefix ++ bytes "fasta-sequence" ++ [0] ++ s

def fastaRecordMessage (H : Hash) (s : Bytes) : Bytes := frame (bytes "record") [H (fastaSequenceMessage s)]

def fastaRecord (H : Hash) (s : Bytes) : Bytes := H (fastaRecordMessage H s)

def fastaSequenceEntry (H : Hash) (s : Bytes) : Entry :=
  let d := fastaRecord H s
  (identityKey H d, entryValue H d d)

def fastaSequenceTranscript (H : Hash) (s : Bytes) : List Bytes :=
  let d := fastaRecord H s
  [fastaSequenceMessage s, fastaRecordMessage H s, frame (bytes "trie-identity") [d], frame (bytes "entry") [d, d]]

/-- Exact sequence-multiset entry values bind the normalized sequence under
    collision freedom on its streaming, record, and entry transcripts. -/
theorem fastaSequence_value_binding {H : Hash} (bound : BoundedHash H) {s t : Bytes}
    (collision : CollisionFreeOn H (fastaSequenceTranscript H s ++ fastaSequenceTranscript H t))
    (h : (fastaSequenceEntry H s).2 = (fastaSequenceEntry H t).2) : s = t := by
  have entryEq : fastaRecord H s = fastaRecord H t :=
    (entry_binding collision
      (valid_two_fields (by decide) (bound _) (bound _))
      (valid_two_fields (by decide) (bound _) (bound _))
      (by simp [fastaSequenceTranscript, fastaRecord]) (by simp [fastaSequenceTranscript, fastaRecord]) h).1
  have streamEq : H (fastaSequenceMessage s) = H (fastaSequenceMessage t) := by
    have eq := frame_binding collision
      (valid_one_field (tag := bytes "record") (by decide) (bound (fastaSequenceMessage s)))
      (valid_one_field (tag := bytes "record") (by decide) (bound (fastaSequenceMessage t)))
      (by simp [fastaSequenceTranscript, fastaRecordMessage])
      (by simp [fastaSequenceTranscript, fastaRecordMessage]) entryEq
    exact (List.cons.inj eq.2).1
  have same := collision (by simp [fastaSequenceTranscript]) (by simp [fastaSequenceTranscript]) streamEq
  exact List.append_cancel_left (as := domainPrefix ++ bytes "fasta-sequence" ++ [0]) same

/-- Forward equivalence for sequence multisets, through the canonical trie. -/
theorem fastaSequence_trie_equivalent (H : Hash) {xs ys : List Bytes} (p : xs.Perm ys) :
    Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = Trie.canonicalStreamingTrie (ys.map (fastaSequenceEntry H)) :=
  Trie.canonicalStreamingTrie_permutation (p.map _)

/-- Binding for FASTA sequence multisets via canonical Merkle tries: a matching
    root requires matching sequence multiplicities under the finite collision
    assumption. The trace includes the leaves, entries and both complete tries. -/
theorem fastaSequence_trie_binding (H : Hash) (bound : BoundedHash H)
    (xs ys : List Bytes) (x y : Trie)
    (hx : Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = some x)
    (hy : Trie.canonicalStreamingTrie (ys.map (fastaSequenceEntry H)) = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H ((xs.flatMap (fastaSequenceTranscript H) ++ ys.flatMap (fastaSequenceTranscript H)) ++ (x.transcript H ++ y.transcript H)))
    (heq : x.digest H = y.digest H) : xs.Perm ys := by
  have entries : (xs.map (fastaSequenceEntry H)).Perm (ys.map (fastaSequenceEntry H)) :=
    Trie.canonicalStreamingTrie_binding H _ _ x y hx hy vx vy
      (collision.restrict (fun _ h => List.mem_append_right _ h)) heq
  apply perm_of_map_perm_on (fastaSequenceEntry H) xs ys _ entries
  intro a ha b hb eq
  apply fastaSequence_value_binding bound _ (congrArg Prod.snd eq)
  apply collision.restrict
  intro m hm
  rcases List.mem_append.mp hm with hm | hm
  · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_flatMap.mpr ⟨a, ha, hm⟩))
  · exact List.mem_append_left _ (List.mem_append_right _ (List.mem_flatMap.mpr ⟨b, hb, hm⟩))

/-! The complete version-two Merkle root for normalized FASTA sequence multisets. -/

inductive Algorithm where
  | blake3
  | sha512
  deriving DecidableEq, Repr

def Algorithm.tag : Algorithm → Bytes
  | blake3 => bytes "blake3"
  | sha512 => bytes "sha512"

def sequenceSpec (algorithm : Algorithm) : Spec :=
  ⟨2, bytes "fasta", bytes "sequence-multiset", bytes "merkle-trie", algorithm.tag⟩

def sequenceContainerDigest (H : Hash) (xs : List Bytes) (t : Trie) : Bytes :=
  containerDigest H (bytes "fasta") (BitVec.ofNat 64 xs.length) (t.digest H)

def sequenceArtifactDigest (H : Hash) (algorithm : Algorithm) (xs : List Bytes) (t : Trie) : Bytes :=
  artifactDigest H (sequenceSpec algorithm) (sequenceContainerDigest H xs t)

def sequenceArtifactTranscript (H : Hash) (algorithm : Algorithm) (xs : List Bytes) (t : Trie) : List Bytes :=
  (xs.flatMap (fastaSequenceTranscript H) ++ t.transcript H) ++
  [frame (bytes "fasta") (containerFields (BitVec.ofNat 64 xs.length) (t.digest H)),
   frame (bytes "artifact") (artifactFields (sequenceSpec algorithm) (sequenceContainerDigest H xs t))]

/-- The modeled fingerprint uses exactly the canonical trie, child count and
    artifact frame. Invalid reference trie construction returns `none`. -/
noncomputable def sequenceFingerprint (H : Hash) (algorithm : Algorithm) (xs : List Bytes) : Option Bytes :=
  (Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H))).map (sequenceArtifactDigest H algorithm xs)

/-- The complete normalized FASTA sequence-multiset root is permutation
    invariant, without any cryptographic assumption. -/
theorem sequenceFingerprint_equivalent (H : Hash) (algorithm : Algorithm)
    {xs ys : List Bytes} (p : xs.Perm ys) :
    sequenceFingerprint H algorithm xs = sequenceFingerprint H algorithm ys := by
  unfold sequenceFingerprint
  rw [fastaSequence_trie_equivalent H p]
  have congr : sequenceArtifactDigest H algorithm xs = sequenceArtifactDigest H algorithm ys := by
    funext t
    simp [sequenceArtifactDigest, sequenceContainerDigest, p.length_eq]
  rw [congr]

private theorem sequenceContainer_valid (H : Hash) (bound : BoundedHash H) (xs : List Bytes) (t : Trie) :
    ValidFields (bytes "fasta" :: containerFields (BitVec.ofNat 64 xs.length) (t.digest H)) := by
  apply valid_two_fields (by decide) (by simp)
  rw [Trie.digest_message]
  exact bound _

private theorem sequenceArtifact_valid (H : Hash) (bound : BoundedHash H)
    (algorithm : Algorithm) (xs : List Bytes) (t : Trie) :
    ValidFields (bytes "artifact" :: artifactFields (sequenceSpec algorithm) (sequenceContainerDigest H xs t)) := by
  intro x hx
  simp only [artifactFields, sequenceSpec, List.mem_cons, List.not_mem_nil, or_false] at hx
  rcases hx with rfl | rfl | rfl | rfl | rfl | rfl | rfl
  · decide
  · simp
  · decide
  · decide
  · decide
  · cases algorithm <;> decide
  · exact bound _

private theorem sequenceContainer_mem (H : Hash) (algorithm : Algorithm) (xs : List Bytes) (t : Trie) :
    frame (bytes "fasta") (containerFields (BitVec.ofNat 64 xs.length) (t.digest H)) ∈ sequenceArtifactTranscript H algorithm xs t := by
  simp [sequenceArtifactTranscript]

private theorem sequenceArtifact_mem (H : Hash) (algorithm : Algorithm) (xs : List Bytes) (t : Trie) :
    frame (bytes "artifact") (artifactFields (sequenceSpec algorithm) (sequenceContainerDigest H xs t)) ∈ sequenceArtifactTranscript H algorithm xs t := by
  simp [sequenceArtifactTranscript]

/-- The complete FASTA sequence-multiset fingerprint binds normalized sequence
    multiplicities if the reference construction succeeds and no collision
    occurs in either complete computation transcript. -/
theorem sequenceFingerprint_binding (H : Hash) (bound : BoundedHash H)
    (algorithm : Algorithm) (xs ys : List Bytes) (x y : Trie)
    (hx : Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = some x)
    (hy : Trie.canonicalStreamingTrie (ys.map (fastaSequenceEntry H)) = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (sequenceArtifactTranscript H algorithm xs x ++ sequenceArtifactTranscript H algorithm ys y))
    (heq : sequenceArtifactDigest H algorithm xs x = sequenceArtifactDigest H algorithm ys y) : xs.Perm ys := by
  have aggregateEq := (artifact_binding collision
    (sequenceArtifact_valid H bound algorithm xs x) (sequenceArtifact_valid H bound algorithm ys y)
    (List.mem_append_left _ (sequenceArtifact_mem H algorithm xs x))
    (List.mem_append_right _ (sequenceArtifact_mem H algorithm ys y)) heq).2
  have trieEq := (container_binding collision
    (sequenceContainer_valid H bound xs x) (sequenceContainer_valid H bound ys y)
    (List.mem_append_left _ (sequenceContainer_mem H algorithm xs x))
    (List.mem_append_right _ (sequenceContainer_mem H algorithm ys y)) aggregateEq).2.2
  apply fastaSequence_trie_binding H bound xs ys x y hx hy vx vy _ trieEq
  apply collision.restrict
  intro m hm
  simp only [List.mem_append] at hm
  rcases hm with (ha | hb) | (ht | hu)
  · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_left _ ha))
  · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_left _ hb))
  · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_right _ ht))
  · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_right _ hu))

/-! Exact FASTQ sequence/quality association in a read-multiset commitment. -/

inductive ReadRole where
  | sequence
  | quality
  deriving DecidableEq, Repr

def ReadRole.identity : ReadRole → Bytes
  | sequence => bytes "sequence"
  | quality => bytes "quality"

def ReadRole.domainTag : ReadRole → Bytes
  | sequence => bytes "fastq-sequence"
  | quality => bytes "fastq-quality"

theorem ReadRole.identity_injective {a b : ReadRole} (h : a.identity = b.identity) : a = b := by
  cases a <;> cases b
  · rfl
  · exact False.elim ((by decide : bytes "sequence" ≠ bytes "quality") h)
  · exact False.elim ((by decide : bytes "quality" ≠ bytes "sequence") h)
  · rfl

def readFieldMessage (role : ReadRole) (payload : Bytes) : Bytes :=
  domainPrefix ++ role.domainTag ++ [0] ++ payload

def readLeafMessage (H : Hash) (role : ReadRole) (payload : Bytes) : Bytes :=
  frame role.domainTag [H (readFieldMessage role payload)]

def readLeafDigest (H : Hash) (role : ReadRole) (payload : Bytes) : Bytes :=
  H (readLeafMessage H role payload)

def readComponentEntry (H : Hash) (role : ReadRole) (payload : Bytes) : Entry :=
  (identityKey H role.identity, entryValue H role.identity (readLeafDigest H role payload))

def readComponentTranscript (H : Hash) (role : ReadRole) (payload : Bytes) : List Bytes :=
  [readFieldMessage role payload, readLeafMessage H role payload,
   frame (bytes "trie-identity") [role.identity],
   frame (bytes "entry") [role.identity, readLeafDigest H role payload]]

/-- A read component's entry commits to both its role (sequence or quality)
    and its exact concatenated byte payload. -/
theorem readComponent_binding {H : Hash} (bound : BoundedHash H) {a b : ReadRole} {x y : Bytes}
    (collision : CollisionFreeOn H (readComponentTranscript H a x ++ readComponentTranscript H b y))
    (h : readComponentEntry H a x = readComponentEntry H b y) : a = b ∧ x = y := by
  have idBound (role : ReadRole) : role.identity.length < 2^64 := by cases role <;> decide
  have tagBound (role : ReadRole) : role.domainTag.length < 2^64 := by cases role <;> decide
  have fieldsEq := entry_binding collision
    (valid_two_fields (by decide) (idBound a) (bound (readLeafMessage H a x)))
    (valid_two_fields (by decide) (idBound b) (bound (readLeafMessage H b y)))
    (by simp [readComponentTranscript, readLeafDigest])
    (by simp [readComponentTranscript, readLeafDigest]) (congrArg Prod.snd h)
  have sameRole := ReadRole.identity_injective fieldsEq.1
  subst b
  have streamEq := frame_binding collision
    (valid_one_field (tagBound a) (bound (readFieldMessage a x)))
    (valid_one_field (tagBound a) (bound (readFieldMessage a y)))
    (by simp [readComponentTranscript, readLeafMessage])
    (by simp [readComponentTranscript, readLeafMessage]) fieldsEq.2
  have eq := collision (by simp [readComponentTranscript]) (by simp [readComponentTranscript]) (List.cons.inj streamEq.2).1
  exact ⟨rfl, List.append_cancel_left (as := domainPrefix ++ a.domainTag ++ [0]) eq⟩

def readEntries (H : Hash) (s q : Bytes) : List Entry :=
  [readComponentEntry H .sequence s, readComponentEntry H .quality q]

def readTranscript (H : Hash) (s q : Bytes) : List Bytes :=
  readComponentTranscript H .sequence s ++ readComponentTranscript H .quality q

/-- Even though trie aggregation is order independent, distinct role identities
    force sequence components to match sequences and quality components to match
    qualities. The multiset of entry values binds the original pair. -/
theorem readPair_binding {H : Hash} (bound : BoundedHash H) {s q s' q' : Bytes}
    (collision : CollisionFreeOn H (readTranscript H s q ++ readTranscript H s' q'))
    (p : (readEntries H s q).Perm (readEntries H s' q')) : s = s' ∧ q = q' := by
  have seqMem : readComponentEntry H .sequence s ∈ readEntries H s' q' :=
    p.mem_iff.mp (by simp [readEntries])
  have qualMem : readComponentEntry H .quality q ∈ readEntries H s' q' :=
    p.mem_iff.mp (by simp [readEntries])
  simp only [readEntries, List.mem_cons, List.not_mem_nil, or_false] at seqMem qualMem
  have seqMatch : s = s' := by
    rcases seqMem with hs | hs
    · exact (readComponent_binding bound (collision.restrict (fun a h => by
        rcases List.mem_append.mp h with h | h
        · exact List.mem_append_left _ (List.mem_append_left _ h)
        · exact List.mem_append_right _ (List.mem_append_left _ h))) hs).2
    · have impossible := (readComponent_binding bound (collision.restrict (fun a h => by
        rcases List.mem_append.mp h with h | h
        · exact List.mem_append_left _ (List.mem_append_left _ h)
        · exact List.mem_append_right _ (List.mem_append_right _ h))) hs).1
      contradiction
  have qualMatch : q = q' := by
    rcases qualMem with hq | hq
    · have impossible := (readComponent_binding bound (collision.restrict (fun a h => by
        rcases List.mem_append.mp h with h | h
        · exact List.mem_append_left _ (List.mem_append_right _ h)
        · exact List.mem_append_right _ (List.mem_append_left _ h))) hq).1
      contradiction
    · exact (readComponent_binding bound (collision.restrict (fun a h => by
        rcases List.mem_append.mp h with h | h
        · exact List.mem_append_left _ (List.mem_append_right _ h)
        · exact List.mem_append_right _ (List.mem_append_right _ h))) hq).2
  exact ⟨seqMatch, qualMatch⟩

/-- Equal canonical Merkle roots of FASTQ read components imply equal paired
    sequences and qualities under the local collision assumption. -/
theorem readPair_trie_binding (H : Hash) (bound : BoundedHash H) (s q s' q' : Bytes)
    (x y : Trie) (hx : Trie.canonicalStreamingTrie (readEntries H s q) = some x)
    (hy : Trie.canonicalStreamingTrie (readEntries H s' q') = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H ((readTranscript H s q ++ readTranscript H s' q') ++ (x.transcript H ++ y.transcript H)))
    (heq : x.digest H = y.digest H) : s = s' ∧ q = q' := by
  apply readPair_binding bound (collision.restrict (fun _ h => List.mem_append_left _ h))
  exact Trie.canonicalStreamingTrie_binding H _ _ x y hx hy vx vy
    (collision.restrict (fun _ h => List.mem_append_right _ h)) heq

/-! Composing paired reads into an unordered FASTQ artifact. -/

/-- A successfully constructed reference trie for a normalized FASTQ read. -/
structure ReadWitness (H : Hash) where
  sequence : Bytes
  quality : Bytes
  trie : Trie
  built : Trie.canonicalStreamingTrie (readEntries H sequence quality) = some trie
  valid : trie.Valid H

def ReadWitness.pair {H : Hash} (r : ReadWitness H) : Bytes × Bytes := (r.sequence, r.quality)

theorem ReadWitness.pair_injective {H : Hash} {a b : ReadWitness H} (h : a.pair = b.pair) : a = b := by
  cases a with
  | mk s q t built valid =>
    cases b with
    | mk s' q' t' built' valid' =>
      simp only [pair, Prod.mk.injEq] at h
      rcases h with ⟨rfl, rfl⟩
      have ht : t = t' := Option.some.inj (built.symm.trans built')
      subst t'
      rfl

def ReadWitness.digest {H : Hash} (r : ReadWitness H) : Bytes :=
  containerDigest H (bytes "fastq-read") 2 (r.trie.digest H)

def ReadWitness.entry {H : Hash} (r : ReadWitness H) : Entry :=
  (identityKey H r.digest, entryValue H r.digest r.digest)

def ReadWitness.transcript {H : Hash} (r : ReadWitness H) : List Bytes :=
  (readTranscript H r.sequence r.quality ++ r.trie.transcript H) ++
  [frame (bytes "fastq-read") (containerFields 2 (r.trie.digest H)),
   frame (bytes "trie-identity") [r.digest], frame (bytes "entry") [r.digest, r.digest]]

private theorem ReadWitness.container_valid {H : Hash} (r : ReadWitness H) (bound : BoundedHash H) :
    ValidFields (bytes "fastq-read" :: containerFields 2 (r.trie.digest H)) := by
  apply valid_two_fields (by decide) (by simp)
  rw [Trie.digest_message]
  exact bound _

/-- A FASTQ read-multiset entry cannot conflate distinct sequence/quality pairs
    unless a hash collision occurs in the corresponding read transcripts. -/
theorem ReadWitness.entry_binding {H : Hash} (bound : BoundedHash H) {a b : ReadWitness H}
    (collision : CollisionFreeOn H (a.transcript ++ b.transcript))
    (h : a.entry = b.entry) : a = b := by
  have da : a.digest.length < 2^64 := bound _
  have db : b.digest.length < 2^64 := bound _
  have sameDigest := (Viinovi.Fingerprint.entry_binding collision
    (valid_two_fields (by decide) da da) (valid_two_fields (by decide) db db)
    (by simp [transcript]) (by simp [transcript]) (congrArg Prod.snd h)).1
  have sameTrie := (container_binding collision (a.container_valid bound) (b.container_valid bound)
    (by simp [transcript]) (by simp [transcript]) sameDigest).2.2
  have samePair := readPair_trie_binding H bound a.sequence a.quality b.sequence b.quality
    a.trie b.trie a.built b.built a.valid b.valid (collision.restrict (by
      intro m hm
      simp only [List.mem_append] at hm
      rcases hm with (ha | hb) | (ht | hu)
      · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_left _ ha))
      · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_left _ hb))
      · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_right _ ht))
      · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_right _ hu)))) sameTrie
  exact pair_injective (Prod.ext samePair.1 samePair.2)

def readMultisetSpec (algorithm : Algorithm) : Spec :=
  ⟨2, bytes "fastq", bytes "read-multiset", bytes "merkle-trie", algorithm.tag⟩

def readMultisetContainer {H : Hash} (reads : List (ReadWitness H)) (t : Trie) : Bytes :=
  containerDigest H (bytes "fastq") (BitVec.ofNat 64 reads.length) (t.digest H)

def readMultisetArtifact {H : Hash} (algorithm : Algorithm) (reads : List (ReadWitness H)) (t : Trie) : Bytes :=
  artifactDigest H (readMultisetSpec algorithm) (readMultisetContainer reads t)

def readMultisetTranscript {H : Hash} (algorithm : Algorithm) (reads : List (ReadWitness H)) (t : Trie) : List Bytes :=
  (reads.flatMap ReadWitness.transcript ++ t.transcript H) ++
  [frame (bytes "fastq") (containerFields (BitVec.ofNat 64 reads.length) (t.digest H)),
   frame (bytes "artifact") (artifactFields (readMultisetSpec algorithm) (readMultisetContainer reads t))]

noncomputable def readMultisetFingerprint {H : Hash} (algorithm : Algorithm) (reads : List (ReadWitness H)) : Option Bytes :=
  (Trie.canonicalStreamingTrie (reads.map ReadWitness.entry)).map (readMultisetArtifact algorithm reads)

/-- Permuting exact sequence/quality pairs leaves the whole FASTQ read-multiset
    fingerprint unchanged, regardless of collision resistance. -/
theorem readMultisetFingerprint_equivalent {H : Hash} (algorithm : Algorithm)
    {xs ys : List (ReadWitness H)} (p : (xs.map ReadWitness.pair).Perm (ys.map ReadWitness.pair)) :
    readMultisetFingerprint algorithm xs = readMultisetFingerprint algorithm ys := by
  have records := perm_of_map_perm_on ReadWitness.pair xs ys (fun a _ b _ h => ReadWitness.pair_injective h) p
  unfold readMultisetFingerprint
  rw [Trie.canonicalStreamingTrie_permutation (records.map ReadWitness.entry)]
  have same : readMultisetArtifact algorithm xs = readMultisetArtifact algorithm ys := by
    funext t
    simp [readMultisetArtifact, readMultisetContainer, records.length_eq]
  rw [same]

private theorem readMultisetContainer_valid {H : Hash} (bound : BoundedHash H)
    (xs : List (ReadWitness H)) (t : Trie) :
    ValidFields (bytes "fastq" :: containerFields (BitVec.ofNat 64 xs.length) (t.digest H)) := by
  apply valid_two_fields (by decide) (by simp)
  rw [Trie.digest_message]
  exact bound _

private theorem readMultisetArtifact_valid {H : Hash} (bound : BoundedHash H)
    (algorithm : Algorithm) (xs : List (ReadWitness H)) (t : Trie) :
    ValidFields (bytes "artifact" :: artifactFields (readMultisetSpec algorithm) (readMultisetContainer xs t)) := by
  intro x hx
  simp only [artifactFields, readMultisetSpec, List.mem_cons, List.not_mem_nil, or_false] at hx
  rcases hx with rfl | rfl | rfl | rfl | rfl | rfl | rfl
  · decide
  · simp
  · decide
  · decide
  · decide
  · cases algorithm <;> decide
  · exact bound _

/-- End-to-end binding for normalized FASTQ read multisets, with both the inner
    read tries and the enclosing artifact trie represented by successful
    reference constructions. -/
theorem readMultisetFingerprint_binding {H : Hash} (bound : BoundedHash H)
    (algorithm : Algorithm) (xs ys : List (ReadWitness H)) (x y : Trie)
    (hx : Trie.canonicalStreamingTrie (xs.map ReadWitness.entry) = some x)
    (hy : Trie.canonicalStreamingTrie (ys.map ReadWitness.entry) = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (collision : CollisionFreeOn H (readMultisetTranscript algorithm xs x ++ readMultisetTranscript algorithm ys y))
    (heq : readMultisetArtifact algorithm xs x = readMultisetArtifact algorithm ys y) :
    (xs.map ReadWitness.pair).Perm (ys.map ReadWitness.pair) := by
  have aggregateEq := (artifact_binding collision
    (readMultisetArtifact_valid bound algorithm xs x) (readMultisetArtifact_valid bound algorithm ys y)
    (by simp [readMultisetTranscript]) (by simp [readMultisetTranscript]) heq).2
  have trieEq := (container_binding collision
    (readMultisetContainer_valid bound xs x) (readMultisetContainer_valid bound ys y)
    (by simp [readMultisetTranscript]) (by simp [readMultisetTranscript]) aggregateEq).2.2
  have entries := Trie.canonicalStreamingTrie_binding H _ _ x y hx hy vx vy
    (collision.restrict (by
      intro m hm
      rcases List.mem_append.mp hm with h | h
      · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_right _ h))
      · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_right _ h)))) trieEq
  have records : xs.Perm ys := by
    apply perm_of_map_perm_on ReadWitness.entry xs ys _ entries
    intro a ha b hb eq
    apply ReadWitness.entry_binding bound _ eq
    apply collision.restrict
    intro m hm
    rcases List.mem_append.mp hm with hm | hm
    · exact List.mem_append_left _ (List.mem_append_left _ (List.mem_append_left _ (List.mem_flatMap.mpr ⟨a, ha, hm⟩)))
    · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_append_left _ (List.mem_flatMap.mpr ⟨b, hb, hm⟩)))
  exact records.map ReadWitness.pair

/-! The real hash output widths discharge reference construction and framing
    validity obligations for normalized content. -/

def Algorithm.width : Algorithm → Nat
  | blake3 => 32
  | sha512 => 64

def FixedHashWidth (H : Hash) (algorithm : Algorithm) : Prop :=
  ∀ input, (H input).length = algorithm.width

theorem FixedHashWidth.bounded {H : Hash} {algorithm : Algorithm} (h : FixedHashWidth H algorithm) : BoundedHash H := by
  intro input
  rw [h input]
  cases algorithm <;> decide

theorem sequenceTrie_total_valid (H : Hash) (algorithm : Algorithm) (fixed : FixedHashWidth H algorithm) (xs : List Bytes) :
    ∃ t, Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = some t ∧ t.Valid H := by
  have keys : ∀ e ∈ xs.map (fastaSequenceEntry H), e.1.length = algorithm.width := by
    intro e he
    obtain ⟨s, _, rfl⟩ := List.mem_map.mp he
    exact fixed _
  obtain ⟨t, ht⟩ := Trie.canonicalStreamingTrie_total _ algorithm.width keys (by cases algorithm <;> decide)
  refine ⟨t, ht, Trie.canonicalStreamingTrie_valid H fixed.bounded _ t ?_ ht⟩
  intro e he
  obtain ⟨s, _, rfl⟩ := List.mem_map.mp he
  exact ⟨fixed.bounded _, fixed.bounded _⟩

/-- Every normalized FASTA sequence multiset has a modeled v2 fingerprint for
    either real hash width. -/
theorem sequenceFingerprint_total (H : Hash) (algorithm : Algorithm) (fixed : FixedHashWidth H algorithm) (xs : List Bytes) :
    ∃ root, sequenceFingerprint H algorithm xs = some root := by
  obtain ⟨t, ht, _⟩ := sequenceTrie_total_valid H algorithm fixed xs
  exact ⟨sequenceArtifactDigest H algorithm xs t, by simp [sequenceFingerprint, ht]⟩

/-- Every normalized FASTQ sequence/quality pair has a valid streaming read
    trie under either real hash width. -/
theorem readWitness_exists (H : Hash) (algorithm : Algorithm) (fixed : FixedHashWidth H algorithm) (s q : Bytes) :
    ∃ r : ReadWitness H, r.sequence = s ∧ r.quality = q := by
  have keys : ∀ e ∈ readEntries H s q, e.1.length = algorithm.width := by
    intro e he
    simp only [readEntries, List.mem_cons, List.not_mem_nil, or_false] at he
    rcases he with rfl | rfl <;> exact fixed _
  obtain ⟨t, ht⟩ := Trie.canonicalStreamingTrie_total _ algorithm.width keys (by cases algorithm <;> decide)
  have vt := Trie.canonicalStreamingTrie_valid H fixed.bounded _ t (by
    intro e he
    simp only [readEntries, List.mem_cons, List.not_mem_nil, or_false] at he
    rcases he with rfl | rfl <;> exact ⟨fixed.bounded _, fixed.bounded _⟩) ht
  exact ⟨⟨s, q, t, ht, vt⟩, rfl, rfl⟩

theorem readMultisetTrie_total_valid {H : Hash} (algorithm : Algorithm) (fixed : FixedHashWidth H algorithm) (xs : List (ReadWitness H)) :
    ∃ t, Trie.canonicalStreamingTrie (xs.map ReadWitness.entry) = some t ∧ t.Valid H := by
  have keys : ∀ e ∈ xs.map ReadWitness.entry, e.1.length = algorithm.width := by
    intro e he
    obtain ⟨r, _, rfl⟩ := List.mem_map.mp he
    exact fixed _
  obtain ⟨t, ht⟩ := Trie.canonicalStreamingTrie_total _ algorithm.width keys (by cases algorithm <;> decide)
  refine ⟨t, ht, Trie.canonicalStreamingTrie_valid H fixed.bounded _ t ?_ ht⟩
  intro e he
  obtain ⟨r, _, rfl⟩ := List.mem_map.mp he
  exact ⟨fixed.bounded _, fixed.bounded _⟩

/-- Every normalized FASTQ read multiset has a modeled v2 fingerprint. -/
theorem readMultisetFingerprint_total {H : Hash} (algorithm : Algorithm) (fixed : FixedHashWidth H algorithm) (xs : List (ReadWitness H)) :
    ∃ root, readMultisetFingerprint algorithm xs = some root := by
  obtain ⟨t, ht, _⟩ := readMultisetTrie_total_valid algorithm fixed xs
  exact ⟨readMultisetArtifact algorithm xs t, by simp [readMultisetFingerprint, ht]⟩

/-! Collision witnesses and the ordered scan invariant. -/

/-- For fixed-width hashes, equal complete FASTA sequence-multiset fingerprints
    are equivalent to equal normalized multisets, conditional on collision
    freedom of their unique completed computation transcripts. -/
theorem sequenceFingerprint_eq_iff_perm (H : Hash) (algorithm : Algorithm)
    (fixed : FixedHashWidth H algorithm) (xs ys : List Bytes)
    (collision : ∀ x y : Trie,
      Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = some x →
      Trie.canonicalStreamingTrie (ys.map (fastaSequenceEntry H)) = some y →
      CollisionFreeOn H (sequenceArtifactTranscript H algorithm xs x ++ sequenceArtifactTranscript H algorithm ys y)) :
    sequenceFingerprint H algorithm xs = sequenceFingerprint H algorithm ys ↔ xs.Perm ys := by
  constructor
  · intro h
    obtain ⟨x, hx, vx⟩ := sequenceTrie_total_valid H algorithm fixed xs
    obtain ⟨y, hy, vy⟩ := sequenceTrie_total_valid H algorithm fixed ys
    have same : sequenceArtifactDigest H algorithm xs x = sequenceArtifactDigest H algorithm ys y := by
      simpa [sequenceFingerprint, hx, hy] using h
    exact sequenceFingerprint_binding H fixed.bounded algorithm xs ys x y hx hy vx vy (collision x y hx hy) same
  · exact sequenceFingerprint_equivalent H algorithm

/-- The analogous end-to-end conditional equivalence for paired normalized
    FASTQ sequence/quality multisets. -/
theorem readMultisetFingerprint_eq_iff_pairPerm {H : Hash} (algorithm : Algorithm)
    (fixed : FixedHashWidth H algorithm) (xs ys : List (ReadWitness H))
    (collision : ∀ x y : Trie,
      Trie.canonicalStreamingTrie (xs.map ReadWitness.entry) = some x →
      Trie.canonicalStreamingTrie (ys.map ReadWitness.entry) = some y →
      CollisionFreeOn H (readMultisetTranscript algorithm xs x ++ readMultisetTranscript algorithm ys y)) :
    readMultisetFingerprint algorithm xs = readMultisetFingerprint algorithm ys ↔
      (xs.map ReadWitness.pair).Perm (ys.map ReadWitness.pair) := by
  constructor
  · intro h
    obtain ⟨x, hx, vx⟩ := readMultisetTrie_total_valid algorithm fixed xs
    obtain ⟨y, hy, vy⟩ := readMultisetTrie_total_valid algorithm fixed ys
    have same : readMultisetArtifact algorithm xs x = readMultisetArtifact algorithm ys y := by
      simpa [readMultisetFingerprint, hx, hy] using h
    exact readMultisetFingerprint_binding fixed.bounded algorithm xs ys x y hx hy vx vy (collision x y hx hy) same
  · exact readMultisetFingerprint_equivalent algorithm

/-- A concrete collision in a finite transcript. -/
def CollisionOn (H : Hash) (inputs : List Bytes) : Prop :=
  ∃ x ∈ inputs, ∃ y ∈ inputs, x ≠ y ∧ H x = H y

theorem collision_of_not_free {H : Hash} {inputs : List Bytes}
    (h : ¬ CollisionFreeOn H inputs) : CollisionOn H inputs := by
  classical
  apply Classical.byContradiction
  intro noCollision
  apply h
  intro a b ha hb heq
  apply Classical.byContradiction
  intro different
  exact noCollision ⟨a, ha, b, hb, different, heq⟩

/-- If two normalized FASTA sequence multisets differ yet their complete
    Merkle artifact digests match, their transcripts contain a collision. -/
theorem sequenceFingerprint_collision (H : Hash) (bound : BoundedHash H)
    (algorithm : Algorithm) (xs ys : List Bytes) (x y : Trie)
    (hx : Trie.canonicalStreamingTrie (xs.map (fastaSequenceEntry H)) = some x)
    (hy : Trie.canonicalStreamingTrie (ys.map (fastaSequenceEntry H)) = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (different : ¬ xs.Perm ys)
    (heq : sequenceArtifactDigest H algorithm xs x = sequenceArtifactDigest H algorithm ys y) :
    CollisionOn H (sequenceArtifactTranscript H algorithm xs x ++ sequenceArtifactTranscript H algorithm ys y) := by
  apply collision_of_not_free
  intro free
  exact different (sequenceFingerprint_binding H bound algorithm xs ys x y hx hy vx vy free heq)

/-- The same collision-witness guarantee for exact sequence/quality pairs. -/
theorem readMultisetFingerprint_collision {H : Hash} (bound : BoundedHash H)
    (algorithm : Algorithm) (xs ys : List (ReadWitness H)) (x y : Trie)
    (hx : Trie.canonicalStreamingTrie (xs.map ReadWitness.entry) = some x)
    (hy : Trie.canonicalStreamingTrie (ys.map ReadWitness.entry) = some y)
    (vx : x.Valid H) (vy : y.Valid H)
    (different : ¬ (xs.map ReadWitness.pair).Perm (ys.map ReadWitness.pair))
    (heq : readMultisetArtifact algorithm xs x = readMultisetArtifact algorithm ys y) :
    CollisionOn H (readMultisetTranscript algorithm xs x ++ readMultisetTranscript algorithm ys y) := by
  apply collision_of_not_free
  intro free
  exact different (readMultisetFingerprint_binding bound algorithm xs ys x y hx hy vx vy free heq)

/-- If a storage backend returns a sorted permutation of the logical entries,
    the scan is exactly the in-memory canonical sort. The storage hypothesis
    is the database/index contract, not an axiom about the hash function. -/
theorem sorted_scan_eq {α : Type} [Ord α] [Std.TransOrd α] [Std.LawfulEqOrd α]
    (scan entries : List α) (p : scan.Perm entries)
    (sorted : scan.Pairwise (fun a b => (compare a b).isLE = true)) :
    scan = canonicalSort entries := by
  have sortScan : canonicalSort scan = scan := List.mergeSort_of_pairwise sorted
  exact sortScan.symm.trans ((canonicalSort_eq_iff_perm scan entries).2 p)

/-- A parallel batch map with source-order collection produces exactly the
    serial mapped stream. This is the functional ordering invariant used by
    the single writer, independent of when individual batches finish. -/
theorem ordered_batch_map {α β : Type} (f : α → β) (batches : List (List α)) :
    (batches.map (List.map f)).flatten = batches.flatten.map f := by
  induction batches with
  | nil => rfl
  | cons batch rest ih =>
      rw [List.map_cons, List.flatten_cons, List.flatten_cons, List.map_append, ih]

/-! Concrete checks of the reference model's bit numbering and leaf buckets. -/

example : Trie.build 4 [([0, 0], [1]), ([0, 0], [1]), ([0, 1], [2])] = some
    (Trie.branch 15 (Trie.bucket [0, 0] [[1], [1]]) (Trie.bucket [0, 1] [[2]])) := by decide

example : Trie.build 3 [([0], [1]), ([128], [2])] = some
    (Trie.branch 0 (Trie.bucket [0] [[1]]) (Trie.bucket [128] [[2]])) := by decide

end Viinovi.Fingerprint

-- Audit the principal theorems. Only standard Lean logical axioms may appear.
#print axioms Viinovi.Fingerprint.encodeFields_injective
#print axioms Viinovi.Fingerprint.Trie.canonicalStreamingTrie_total
#print axioms Viinovi.Fingerprint.Trie.reduceBuckets_digest
#print axioms Viinovi.Fingerprint.Trie.canonicalStreamingTrie_binding
#print axioms Viinovi.Fingerprint.sequenceFingerprint_eq_iff_perm
#print axioms Viinovi.Fingerprint.readMultisetFingerprint_eq_iff_pairPerm
#print axioms Viinovi.Fingerprint.sequenceFingerprint_collision
#print axioms Viinovi.Fingerprint.readMultisetFingerprint_collision
#print axioms Viinovi.Fingerprint.sorted_scan_eq
#print axioms Viinovi.Fingerprint.ordered_batch_map
