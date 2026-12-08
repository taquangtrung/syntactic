{-# LANGUAGE OverloadedStrings #-}
module Main (main) where

import qualified Data.Map as Map
import Data.List (sortOn)

-- | A point in the plane.
data Point = Point { px :: Double, py :: Double }
  deriving (Show, Eq)

class Shape a where
  area :: a -> Double

distance :: Point -> Point -> Double
distance (Point x1 y1) (Point x2 y2) = sqrt ((x2 - x1) ^ 2 + (y2 - y1) ^ 2)

main :: IO ()
main = do
  let scores = Map.fromList [("a", 3), ("b", 1)] :: Map.Map String Int
  mapM_ print (sortOn snd (Map.toList scores))
  putStrLn $ "distance " ++ show (distance (Point 0 0) (Point 3 4))
