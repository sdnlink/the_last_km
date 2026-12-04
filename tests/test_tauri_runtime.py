import os
from pathlib import Path
import tempfile
import unittest

from tools.run_tauri_desktop import command


class TauriRuntimeTests(unittest.TestCase):
    def setUp(self):
        temp=tempfile.TemporaryDirectory();self.addCleanup(temp.cleanup)
        self.root=Path(temp.name)
        self.binary=self.root/'desktop';self.binary.write_bytes(b'binary')
        self.home=self.root/'profile'

    def test_runtime_keeps_binary_and_project_readonly_and_does_not_mount_host_libraries(self):
        cmd=command(self.binary,self.root,self.home,'runtime:test',['--help'],{})
        self.assertIn(f'type=bind,source={self.root},target={self.root},readonly',cmd)
        self.assertIn(str(self.binary),cmd)
        self.assertIn('runtime:test',cmd)
        self.assertIn(f'{os.getuid()}:{os.getgid()}',cmd)
        self.assertNotIn('source=/lib', ' '.join(cmd))
        self.assertNotIn('--privileged',cmd)

    def test_gui_requires_display_but_library_diagnostics_do_not(self):
        with self.assertRaisesRegex(ValueError,'图形显示'):
            command(self.binary,self.root,self.home,'runtime:test',[],{})
        cmd=command(self.binary,self.root,self.home,'runtime:test',[],{},check=True)
        self.assertEqual(cmd[-3:],['/usr/bin/ldd','runtime:test',str(self.binary)])

    def test_task_files_outside_project_are_mounted_individually(self):
        inputs=self.root/'inputs';inputs.mkdir()
        project=self.root/'project';project.mkdir()
        binary=project/'desktop';binary.write_bytes(b'binary')
        task=inputs/'task with spaces.json';task.write_text('{}')
        cmd=command(binary,project,self.home,'runtime:test',['--task-file',str(task)],{'DISPLAY':':199'})
        self.assertIn(f'type=bind,source={task},target={task},readonly',cmd)
        self.assertEqual(cmd[-2:],['--task-file',str(task)])


if __name__=='__main__':
    unittest.main()
