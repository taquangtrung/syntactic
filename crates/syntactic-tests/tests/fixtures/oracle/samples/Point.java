package demo.orbit;

import java.util.List;
import java.util.stream.Collectors;

/** A point in the plane. */
public record Point(double x, double y) {
    public double distanceTo(Point other) {
        double dx = x - other.x();
        double dy = y - other.y();
        return Math.sqrt(dx * dx + dy * dy);
    }
}

sealed interface Shape permits Circle, Square {}
final class Circle implements Shape {}
final class Square implements Shape {}

class Main {
    @SuppressWarnings("unused")
    public static void main(String[] args) {
        var points = List.of(new Point(0, 0), new Point(3, 4));
        String text = points.stream().map(Point::toString).collect(Collectors.joining(", "));
        // a comment
        System.out.println("points: " + text);
    }
}
