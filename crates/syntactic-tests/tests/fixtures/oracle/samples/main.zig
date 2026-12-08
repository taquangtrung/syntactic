const std = @import("std");

const Point = struct {
    x: f32,
    y: f32,

    pub fn len(self: Point) f32 {
        return @sqrt(self.x * self.x + self.y * self.y);
    }
};

pub fn main() !void {
    const stdout = std.io.getStdOut().writer();
    var total: u32 = 0;
    for (0..10) |i| {
        if (i % 2 == 0) total += @intCast(i);
    }
    // print the total
    try stdout.print("total: {d}\n", .{total});
    const p = Point{ .x = 3, .y = 4 };
    _ = p.len();
}
