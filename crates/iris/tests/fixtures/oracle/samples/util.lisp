;;;; Utilities
(defpackage :orbit
  (:use :common-lisp)
  (:export #:distance))

(in-package :orbit)

(defun distance (x1 y1 x2 y2)
  "The distance between two points."
  (sqrt (+ (expt (- x2 x1) 2) (expt (- y2 y1) 2))))

(defmacro with-total ((var) &body body)
  `(let ((,var 0)) ,@body ,var))

(defparameter *limit* 10)
(format t "~a~%" (loop for i from 1 to *limit* sum i))
#| a block
   comment |#
