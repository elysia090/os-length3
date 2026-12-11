#!/usr/bin/env python3
"""Small source/admission/serial-receipt checks, not a guest boot oracle."""
import copy
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

from reference import child_pid, pinned_bytes, printed, result_lines
from verify import PIN, acquire, authenticated_path, board_layout, linux_setup


class SourceContract(unittest.TestCase):
    def setUp(self):
        self.folder = Path(os.environ["DEBIAN_INPUTS"]).resolve()

    def linked(self, root, names, changed, edit):
        for name in names:
            if name == changed:
                data = (self.folder/name).read_bytes()
                changed_data = edit(data)
                self.assertNotEqual(data, changed_data)
                self.assertEqual(len(data), len(changed_data))
                (root/name).write_bytes(changed_data)
            else:
                (root/name).symlink_to(self.folder/name)

    def test_signed_release_and_installer_manifest(self):
        names = ["InRelease","SHA256SUMS",*PIN["keys"]]
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)
            self.linked(p,names,"InRelease",lambda b:b.replace(b"Version: 13.8",b"Version: 13.9",1))
            with self.assertRaises(subprocess.CalledProcessError):
                authenticated_path(p)
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)
            self.linked(p,names,"SHA256SUMS",lambda b:b.replace(PIN["sources"]["linux"][1].encode(),b"0"*64))
            with self.assertRaisesRegex(ValueError,"installer member"):
                authenticated_path(p)

    def test_missing_and_altered_input_are_not_refetched(self):
        with tempfile.TemporaryDirectory() as t:
            p = Path(t)
            with self.assertRaisesRegex(ValueError,"missing or wrong length"):
                acquire(p,False)
            name = next(iter(PIN["keys"]))
            self.linked(p,[name],name,lambda b:bytes([b[0]^1])+b[1:])
            with self.assertRaisesRegex(ValueError,"SHA256 mismatch"):
                acquire(p,False)
            (p/"initrd.gz").write_bytes(b"not the verified image")
            with self.assertRaisesRegex(ValueError,"changed before handoff"):
                pinned_bytes(p,"initrd.gz")

    def test_board_placements_and_no_pid1_override(self):
        linux_setup(self.folder)
        board = copy.deepcopy(PIN["board"])
        command = PIN["commandLine"].encode()
        self.assertEqual(board_layout(board,command),512*1024*1024)
        board["zeroPage"] = board["gdt"]
        with self.assertRaisesRegex(ValueError,"pointer placement"):
            board_layout(board,command)
        with self.assertRaisesRegex(ValueError,"unmodified /init"):
            board_layout(PIN["board"],command+b" rdinit=/bin/sh")


class SerialContract(unittest.TestCase):
    def test_only_the_complete_guest_line_counts(self):
        msg = PIN["expect"]["firstShell"]
        rx = re.compile(printed(msg))
        self.assertIsNone(rx.search(("+ echo '"+msg+"'\r\n").encode()))
        self.assertIsNone(rx.search((msg+" extra\r\n").encode()))
        self.assertIsNotNone(rx.search(("ignore\r\n"+msg+"\r\n").encode()))

    def test_results_are_ordered_and_tied_to_a_live_child_and_nonce(self):
        nonce = "a38bb"
        ip, val, rc = map(re.compile,result_lines(nonce))
        pidline = ("PID["+nonce+"]:"+ " ".join(PIN["expect"]["pid1Argv"])+
                   " |47|"+PIN["kernelVersion"]+"\r\n").encode()
        echo = b"+ printf 'VAL[a38bb]:37'\r\nRC[stale]:37\r\n"
        self.assertIsNone(val.search(echo))
        self.assertIsNone(rc.search(echo))
        with self.assertRaisesRegex(ValueError,"not PID1"):
            child_pid(ip.search(pidline.replace(b"|47|",b"|1|")))
        self.assertIsNone(ip.search(pidline.replace(b"/bin/sh -e /init ",b"/bin/sh ")))
        self.assertIsNone(ip.search(pidline.replace(b"a38bb",b"prior")))
        self.assertEqual(child_pid(ip.search(pidline)),47)
        # The reader advances its cursor after each accepted line. Earlier
        # unrelated output, including a status printed before the value, isn't
        # evidence of the child status after this foreground command.
        data = pidline + b"RC[a38bb]:37\r\nVAL[a38bb]:37\r\n"
        v = val.search(data,ip.search(data).end())
        self.assertIsNone(rc.search(data,v.end()))
        self.assertIsNotNone(rc.search(data+b"RC[a38bb]:37\r\n",v.end()))
        self.assertIsNone(val.search(b"VAL[a38bb]:370\n"))


if __name__ == "__main__":
    unittest.main()
