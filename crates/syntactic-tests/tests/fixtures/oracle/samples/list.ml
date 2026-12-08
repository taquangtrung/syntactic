(* Lists and records *)
type point = { x : float; y : float }

let distance a b =
  let dx = a.x -. b.x and dy = a.y -. b.y in
  sqrt ((dx *. dx) +. (dy *. dy))

let rec sum = function
  | [] -> 0
  | head :: tail -> head + sum tail

module Shape = struct
  type t = Circle of float | Square of float
  let area = function
    | Circle r -> 3.14159 *. r *. r
    | Square s -> s *. s
end

let () = Printf.printf "%d %s\n" (sum [ 1; 2; 3 ]) "done"
