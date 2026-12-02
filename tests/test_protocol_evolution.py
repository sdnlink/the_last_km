"""Protocol children remain compatible with the independent evolution controller."""
import unittest
from unittest.mock import patch

from auto_monitor.evolution import Evolution, git
from tests import test_evolution as evolution_fixtures
from tests.test_evolution import FIX, REGRESSION
from tests.test_function_assignment_ids import final_task
from tests.test_protocol_pipeline import ProtocolProvider, message
from tests.test_supervisor import _verdict


class ProtocolEvolutionTests(unittest.TestCase):
    def test_protocol_child_delivers_real_fix_before_independent_promotion(self):
        fixture = evolution_fixtures.EvolutionTests()
        fixture.setUp()
        self.addCleanup(fixture.doCleanups)
        task = final_task(file='auto_monitor/supervisor.py')
        task.update(symbol='repair_target', test_files=['tests/test_evolution_fix.py'], check_ids=['auto:1'])
        worker = ProtocolProvider('worker', [{**message('submit', '修正 supervisor 返回结果并新增行为回归'),
            'execute': lambda _: ('Path("tests/test_evolution_fix.py").write_text(' + repr(REGRESSION) + ')\n'
                                  'Path("auto_monitor/supervisor.py").write_text(' + repr(FIX) + ')')}])
        reviewer = ProtocolProvider('reviewer', [
            message('dispatch', plan=[task], modules=_verdict('continue')['modules']),
            message('accept', module_ids=['main'], evidence=['auto_monitor/supervisor.py'])])
        fixture.config.provider, fixture.config.reviewer = worker, reviewer
        fixture.config.pipeline_mode = 'protocol'
        engine = Evolution(fixture.config, evidence_roots=[fixture.evidence],
                           directory=fixture.root/'protocol-evolution', log=lambda _: None)
        with patch.object(engine, '_activate', return_value=True):
            record = engine.run()
        self.assertEqual(record['phase'], 'promoted', record.get('summary'))
        self.assertNotEqual(git(fixture.source, 'rev-parse', 'HEAD'), fixture.base)
        self.assertEqual((fixture.source/'auto_monitor/supervisor.py').read_text(), FIX)
        self.assertEqual(len(worker.calls), 1)


if __name__ == '__main__':
    unittest.main()
