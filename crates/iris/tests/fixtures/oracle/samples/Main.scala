package orbit

import scala.util.{Try, Success}

case class Point(x: Double, y: Double):
  def +(other: Point): Point = Point(x + other.x, y + other.y)

trait Shape { def area: Double }

object Main {
  def main(args: Array[String]): Unit = {
    val total = (1 to 10).filter(_ % 2 == 0).sum
    val greeting = s"total is $total"
    // a line comment
    /* a block comment */
    Try(args.head) match {
      case Success(first) => println(first)
      case _              => println(greeting)
    }
  }
}
