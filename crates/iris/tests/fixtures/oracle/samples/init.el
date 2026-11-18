;;; init.el --- settings  -*- lexical-binding: t -*-

;;; Commentary:
;; A few settings.

;;; Code:
(require 'package)

(defun orbit-distance (x1 y1 x2 y2 &optional scale)
  "Return the distance between two points, times SCALE."
  (* (or scale 1)
     (sqrt (+ (expt (- x2 x1) 2) (expt (- y2 y1) 2)))))

(defvar orbit-limit 10 "How many orbits.")
(setq-local fill-column 80)
(define-minor-mode orbit-mode "Orbit mode." :lighter " Orbit")
(cl-defstruct point x y)
(add-hook 'prog-mode-hook #'display-line-numbers-mode)
(message "loaded %s" (format-time-string "%H:%M"))

(provide 'init)
;;; init.el ends here
