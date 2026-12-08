defmodule Orbit.Point do
  @moduledoc """
  A point in the plane.
  """
  defstruct x: 0, y: 0

  @doc "The distance between two points."
  def distance(%__MODULE__{x: x1, y: y1}, %__MODULE__{x: x2, y: y2}) do
    :math.sqrt(:math.pow(x2 - x1, 2) + :math.pow(y2 - y1, 2))
  end

  defp label(point), do: "point at #{point.x}, #{point.y}"

  def classify(n) when is_integer(n) and n > 0, do: :positive
  def classify(_), do: :other
end

# pipelines and sigils
[1, 2, 3]
|> Enum.map(&(&1 * 2))
|> IO.inspect(label: ~s(doubled))
