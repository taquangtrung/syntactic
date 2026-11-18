-module(server).
-export([start/0, loop/1]).

%% Starts the server.
start() ->
    spawn(fun() -> loop(#{count => 0}) end).

loop(State = #{count := Count}) ->
    receive
        {add, N} when is_integer(N) ->
            loop(State#{count := Count + N});
        {get, From} ->
            From ! {count, Count},
            loop(State);
        stop ->
            io:format("stopping after ~p~n", [Count]),
            ok
    end.
