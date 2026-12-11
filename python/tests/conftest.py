"""The fixtures which several modules of the tests share."""

import _thread
import sys
import threading
from collections.abc import Callable, Generator
from contextlib import AbstractContextManager, contextmanager

import pytest


@contextmanager
def _interrupting() -> Generator[None]:
    """Interrupts the main thread once a call of the block lets go of the GIL.

    A thread waits for the GIL from the start of the block on, and the switch interval
    keeps the main thread from handing it over in the eval loop, so the thread only gets
    it once a call of the block releases it, whatever else the machine runs. The
    interrupt is then raised where the signals are checked next: in the call, if it
    checks them while it runs, or else once it returned.
    """
    ready = threading.Event()

    def interrupt() -> None:
        ready.wait()
        _thread.interrupt_main()

    switch = sys.getswitchinterval()
    sys.setswitchinterval(1000.0)
    interrupter = threading.Thread(target=interrupt)
    interrupter.start()
    try:
        ready.set()
        yield
    finally:
        sys.setswitchinterval(switch)
        interrupter.join()


@pytest.fixture
def interrupting() -> Callable[[], AbstractContextManager[None]]:
    """A block whose call is interrupted while it runs without the GIL, see `_interrupting`."""
    return _interrupting
