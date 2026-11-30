; Optional independent oracle: z3 -smt2 decision.smt2
; Expected: unsat, unsat, unsat, sat.
(set-logic QF_BV)
(define-sort Tick () (_ BitVec 8))
(define-fun finish ((gate Bool) (lead Tick)) Tick
  (ite (and gate (bvule (bvsub #x15 lead) #x10)) #x10 #x20))

(declare-const gated Bool)
(declare-const shift Tick)
(assert (or (= shift #x04) (= shift #x05) (= shift #x06)))
(push 1)
; Seek a counterexample to the registered logical outcomes.
(assert (distinct (finish gated shift)
                  (ite (and gated (distinct shift #x04)) #x10 #x20)))
(check-sat)
(pop 1)

(define-fun separation ((lead Tick)) (_ BitVec 1)
  (ite (distinct (finish true lead) (finish false lead)) #b1 #b0))
(define-fun allowed ((grant (_ BitVec 3))) (_ BitVec 3)
  (bvand grant (concat (concat (separation #x06) (separation #x05))
                       (separation #x04))))
(define-fun choose ((grant (_ BitVec 3))) Tick
  (ite (= ((_ extract 0 0) (allowed grant)) #b1) #x04
  (ite (= ((_ extract 1 1) (allowed grant)) #b1) #x05
  (ite (= ((_ extract 2 2) (allowed grant)) #b1) #x06 #xff))))
(push 1)
(assert (not (and (= (choose #b111) #x05) (= (choose #b101) #x06))))
(check-sat)
(pop 1)

(define-fun original ((ok Bool) (cost Tick)) Bool
  (or (and ok (= cost #x01)) (and (not ok) (= cost #x03))))
(define-fun twin ((ok Bool) (cost Tick)) Bool
  (or (and ok (= cost #x03)) (and (not ok) (= cost #x01))))
(declare-const result-ok Bool)
(declare-const result-cost Tick)
(push 1)
; The individual projections agree, including outside their support.
(assert (not (and
  (= (or (original true result-cost) (original false result-cost))
     (or (twin true result-cost) (twin false result-cost)))
  (= (or (original result-ok #x01) (original result-ok #x03))
     (or (twin result-ok #x01) (twin result-ok #x03))))))
(check-sat)
(pop 1)
(push 1)
; The joint relation does not agree. A success at cost 1 is its witness.
(assert (and (original true #x01) (not (twin true #x01))))
(check-sat)
(pop 1)
