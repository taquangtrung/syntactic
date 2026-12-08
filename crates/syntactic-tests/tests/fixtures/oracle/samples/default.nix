{ pkgs ? import <nixpkgs> { }, lib, ... }:

let
  version = "1.2.0";
  # build inputs
  inputs = with pkgs; [ openssl pkg-config ];
in
pkgs.stdenv.mkDerivation rec {
  pname = "orbit";
  inherit version;
  src = ./.;
  buildInputs = inputs;
  meta = {
    description = "Plots orbits, version ${version}";
    license = lib.licenses.mit;
  };
  enableDebug = if pkgs.stdenv.isLinux then true else false;
}
