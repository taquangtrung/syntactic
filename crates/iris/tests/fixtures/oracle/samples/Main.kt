package demo.orbit

import kotlin.math.sqrt

/** A point in the plane. */
data class Point(val x: Double, val y: Double) {
    fun distanceTo(other: Point): Double {
        val dx = x - other.x
        val dy = y - other.y
        return sqrt(dx * dx + dy * dy)
    }
}

sealed interface Shape
object Origin : Shape

fun main(args: Array<String>) {
    val points = listOf(Point(0.0, 0.0), Point(3.0, 4.0))
    // Prints the distance
    println("distance: ${points[0].distanceTo(points[1])}")
    when (val n = args.size) {
        0 -> println("no arguments")
        else -> println("$n arguments")
    }
}
