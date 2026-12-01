package com.ryanheise.audioservice;

/** Rillune: where what is pressed outside the app goes first. */
public final class Direct {
    private Direct() {}

    public interface To {
        /** Whether it took it. */
        boolean on(String what, long position);
    }

    public static volatile To to;
}
