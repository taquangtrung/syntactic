;; Utilities
(define (square x) (* x x))

(define (distance x1 y1 x2 y2)
  (sqrt (+ (square (- x2 x1)) (square (- y2 y1)))))

(define-syntax swap!
  (syntax-rules ()
    ((_ a b) (let ((tmp a)) (set! a b) (set! b tmp)))))

(let loop ((i 0) (total 0))
  (if (< i 10)
      (loop (+ i 1) (+ total i))
      (display total)))
(display "done\n")
(define flag #t)
